//! `deck_pipe_server`: Native Rust Windows named-pipe server foundation
//! matching `JobDeckWire.cs` (`\\.\pipe\maelstrom-deck-<SHA256_24>`, 4-byte LE framing).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.host.deck-pipe",
        inputs: &["pipe-requests"],
        outputs: &["pipe-replies", "input-events"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Intent,
            maelstrom_core::data_service::DataTopic::Resources,
            maelstrom_core::data_service::DataTopic::Actions,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[
        "platform.vision.position-hud",
        "platform.vision.position-plausibility",
        "platform.vision.trial-burst",
    ],
};

use std::io::{Read, Write};
use std::path::Path;

use crate::client_preflight::sha256_hex;

pub const MIN_FRAME_BYTES: usize = 2;
pub const MAX_FRAME_BYTES: usize = 262_144;

/// Normalizes `data_root` identically to .NET's
/// `Path.TrimEndingDirectorySeparator(Path.GetFullPath(dataRoot)).ToUpperInvariant()`
/// even when `data_root` does not yet exist, contains forward slashes, or has `.`/`..` segments.
pub fn canonicalize_pipe_root_key(data_root: &Path) -> String {
    use std::path::{Component, PathBuf};

    // `std::path::absolute` is `GetFullPathNameW` on Windows, which is what .NET's
    // `Path.GetFullPath` calls. `fs::canonicalize` must not be used: it resolves junctions,
    // `subst` drives and mapped drives (to an extended UNC path), which .NET does not, so the
    // two hosts would derive different pipe names for the same data root.
    let base = std::path::absolute(data_root).unwrap_or_else(|_| data_root.to_path_buf());
    let mut normalized = PathBuf::new();
    for comp in base.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    let mut s = normalized.to_string_lossy().trim().replace('/', "\\");
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{unc}");
    } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    // Match Path.TrimEndingDirectorySeparator: keep trailing `\` on a bare drive root like `C:\`.
    while s.ends_with('\\') {
        let is_drive_root = s.len() == 3 && s.as_bytes()[1] == b':';
        if is_drive_root {
            break;
        }
        s.pop();
    }
    // .NET `ToUpperInvariant` is a simple 1:1 case map; keep characters whose full Unicode
    // uppercase expands (e.g. `ß` -> `SS`) unchanged, as .NET does.
    s.chars()
        .map(|c| {
            let mut up = c.to_uppercase();
            match (up.next(), up.next()) {
                (Some(u), None) => u,
                _ => c,
            }
        })
        .collect()
}

/// Computes the deterministic `JobDeckWire` pipe name for `data_root`:
/// `\\.\pipe\maelstrom-deck-<SHA256_UPPER_HEX_24>`.
pub fn pipe_name_for_root(data_root: &Path) -> String {
    let key = canonicalize_pipe_root_key(data_root);
    let digest = sha256_hex(key.as_bytes()).to_ascii_uppercase();
    format!(r"\\.\pipe\maelstrom-deck-{}", &digest[..24])
}

/// Passively enumerates active `\\.\pipe\maelstrom-*` Windows named-pipe listeners without
/// connecting to, writing to, or spawning any host process.
pub fn discover_active_maelstrom_pipes() -> Vec<String> {
    let mut pipes = Vec::new();
    #[cfg(windows)]
    {
        if let Ok(entries) = std::fs::read_dir(r"\\.\pipe\") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.to_ascii_lowercase().starts_with("maelstrom-") {
                    pipes.push(format!(r"\\.\pipe\{name}"));
                }
            }
        }
    }
    pipes.sort();
    pipes.dedup();
    pipes
}

/// Read-only diagnostic report for Windows named-pipe listener and endpoint discovery.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PipeEndpointDiagnostics {
    pub data_root_input: String,
    pub canonical_key: String,
    pub expected_pipe_name: String,
    pub expected_pipe_listening: bool,
    pub active_maelstrom_pipes: Vec<String>,
    pub diagnostic_hint: String,
}

/// Diagnoses whether a `JobDeckWire` named pipe is listening for `data_root` and lists all
/// active `maelstrom-*` listeners so data-root spelling mismatches are immediately visible.
pub fn diagnose_pipe_endpoint(data_root: &Path) -> PipeEndpointDiagnostics {
    let canonical_key = canonicalize_pipe_root_key(data_root);
    let expected_pipe_name = pipe_name_for_root(data_root);
    let active_maelstrom_pipes = discover_active_maelstrom_pipes();
    let expected_pipe_listening = active_maelstrom_pipes
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&expected_pipe_name));
    let diagnostic_hint = if expected_pipe_listening {
        "Expected maelstrom named-pipe listener is active.".to_string()
    } else if !active_maelstrom_pipes.is_empty() {
        "Another maelstrom pipe is active; verify MAELSTROM_DATA_ROOT spelling/path matches the running host."
            .to_string()
    } else {
        "No maelstrom named-pipe listener is active; open Maelstrom Card Deck or start --deck-host / --serve-pipe."
            .to_string()
    };
    PipeEndpointDiagnostics {
        data_root_input: data_root.to_string_lossy().to_string(),
        canonical_key,
        expected_pipe_name,
        expected_pipe_listening,
        active_maelstrom_pipes,
        diagnostic_hint,
    }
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

/// Resolves sensor ROIs from an explicit `rois` map or a `hud_calib` JSON document.
///
/// Owns request-to-ROI interpretation for sensor evaluation only. It does not
/// capture frames, evaluate sensors or grant input authority. Explicit ROIs win;
/// calibration entries fill gaps using the supplied frame dimensions. Malformed
/// calibration fails closed with `Err` so the caller never evaluates against a
/// silently guessed rectangle.
///
/// With the frame in hand (`bgra`) and no explicit `ui_scale`, the GUI scale is measured from
/// the hotbar (`hud_scale::resolve_hud_rois`): the size-derived scale was 4 where Minecraft drew
/// at 3 (MC-HUD-SCALE-20261207). Without a frame the size-derived scale is used.
pub fn sensor_rois_from_request(
    request: &serde_json::Value,
    width: u32,
    height: u32,
    bgra: Option<&[u8]>,
) -> Result<std::collections::BTreeMap<String, crate::adapter_sensors::SensorRoiRect>, String> {
    let mut rois: std::collections::BTreeMap<String, crate::adapter_sensors::SensorRoiRect> =
        request
            .get("rois")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
    if let Some(calib) = request.get("hud_calib").and_then(|v| v.as_str()) {
        let explicit_scale = request
            .get("ui_scale")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        let resolved = match bgra {
            Some(frame) => {
                crate::hud_scale::resolve_hud_rois(calib, frame, width, height, explicit_scale)?.0
            }
            None => {
                crate::adapter_sensors::parse_hud_calib_rois(calib, width, height, explicit_scale)?
            }
        };
        for (key, roi) in resolved {
            rois.entry(key).or_insert(roi);
        }
    }
    Ok(rois)
}

/// `evaluate-sensors` request for qualify-pack. Without ROIs every manifest sensor reads
/// `missing-roi`, so the workspace's `hud-calib.json` is sent when present. Requests
/// `use_cached_frame: true` so sensors measure the exact same frame verified by the preceding
/// `capture-frame-meta` step (same-frame timestamp, client dimensions, ROI rects, detected orbs,
/// optional bounded `.bmp` HUD crop export, and readings).
fn sensor_qualification_request(
    slug: &str,
    ws_dir: &Path,
    export_hud_crop_path: Option<&Path>,
) -> serde_json::Value {
    let mut req = serde_json::json!({
        "command": "evaluate-sensors",
        "slug": slug,
        "use_cached_frame": true,
        "wait_ms": 0,
    });
    if let Ok(calib) = std::fs::read_to_string(ws_dir.join("hud-calib.json")) {
        req["hud_calib"] = serde_json::json!(calib);
    }
    if let Some(crop_path) = export_hud_crop_path {
        req["export_hud_crop_path"] = serde_json::json!(crop_path.to_string_lossy());
    }
    req
}

/// Fails a `capture-frame-meta` qualification step unless it actually returned a frame:
/// the command answers `ok: true, has_frame: false` when Windows Graphics Capture has not
/// delivered a frame yet, and Codex's P-1 live run passed that step without one.
fn fail_step_without_frame(step: &mut serde_json::Value) {
    if step["detail"]["has_frame"] != serde_json::json!(true) {
        step["ok"] = serde_json::json!(false);
        step["reason"] = serde_json::json!("no captured frame (has_frame != true)");
    }
}

/// Fails a passing `evaluate-sensors` step unless at least one reading is a typed measurement
/// (`ratio`, `text` or `matched`), and lists every other reading with its reason under
/// `unresolved_sensors` (sensor -> reason, e.g. `missing-roi:fishing.energyOrb`, an
/// out-of-bounds ROI, `unsupported-sensor-kind`). Counting only "not missing-roi" let all-unknown
/// readings pass (Codex P-1 offline follow-up, 2026-12-02). A partly calibrated pack still passes
/// for the sensors it can read, with the gaps listed.
fn fail_step_on_missing_rois(step: &mut serde_json::Value) {
    if step["ok"] != serde_json::json!(true) {
        return;
    }
    let Some(readings) = step["detail"]["readings"].as_object() else {
        step["ok"] = serde_json::json!(false);
        step["error"] = serde_json::json!("no sensor readings");
        return;
    };
    let mut unresolved = serde_json::Map::new();
    let mut measured = 0usize;
    for (sensor, value) in readings {
        match value["kind"].as_str() {
            Some("ratio" | "matched") => measured += 1,
            Some("text") => {
                if value["value"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty())
                {
                    measured += 1;
                } else {
                    unresolved.insert(sensor.clone(), serde_json::json!("empty-ocr-text"));
                }
            }
            Some("unknown") => {
                unresolved.insert(sensor.clone(), value["value"].clone());
            }
            _ => {
                unresolved.insert(sensor.clone(), serde_json::json!("unrecognized reading"));
            }
        }
    }
    if measured == 0 {
        step["ok"] = serde_json::json!(false);
        step["error"] = serde_json::json!("no sensor produced a measurement");
    }
    step["measured_sensors"] = serde_json::json!(measured);
    step["unresolved_sensors"] = serde_json::Value::Object(unresolved);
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

/// Polling interval in milliseconds used while waiting on an overlapped `ConnectNamedPipe`
/// or client request read so an idle `--serve-pipe` host observes `--stop-file` promptly
/// (~25 ms) without busy-spinning or requiring a wake-up client request.
#[cfg(windows)]
const PIPE_STOP_POLL_INTERVAL_MS: u32 = 25;

/// How far resident vitals may lag the newest context observation and still be used. Frames that
/// stop carrying the gauges must not leave an old reading in force. Same window as the engine's
/// `VITALS_CARRY_MS`.
const RESIDENT_VITALS_CARRY_MS: u64 = 5_000;

/// Sustained quiet (no human input, target in front) before NORMAL mode resumes live input.
/// `AGENTS.md` sets "at least 3 s of sustained quiet after mouse movement".
const RESUME_QUIET_MS: u64 = 3_000;

/// Evaluates whether resident observed vitals are still within the 5-second carry window
/// (`RESIDENT_VITALS_CARRY_MS`, owner decision 2026-12-03, audit E-010) across two distinct clock
/// domains (never subtracting across unrelated clocks):
/// 1. Observation clock domain:
///    - Context lag: `ctx_captured_ms - res_captured_ms <= 5_000 ms` (newer frame without vitals).
///    - Explicit eval lag: when caller supplies JSON `"now_ms"` (`eval_obs_now_ms = Some(t)`),
///      `t - res_captured_ms <= 5_000 ms` (advancing observation time with no newer frame).
/// 2. Host monotonic clock domain:
///    - When a monotonic host clock is injected (`--serve-pipe` / `--run-host`), fails closed if
///      no host receive stamp was recorded or if `current_host_ms - recorded_host_ms > 5_000 ms`.
///    - Otherwise, when both a host receive stamp and command `now_ms` are present, enforces
///      `current_host_ms - recorded_host_ms <= 5_000 ms`.
/// Always fails closed if `res_captured_ms == 0`.
fn resident_vitals_recent(
    ctx_captured_ms: u64,
    res_captured_ms: u64,
    eval_obs_now_ms: Option<u64>,
    recorded_host_ms: Option<u64>,
    current_host_ms: Option<u64>,
    strict_host_clock: bool,
) -> bool {
    if res_captured_ms == 0 {
        return false;
    }
    if ctx_captured_ms.saturating_sub(res_captured_ms) > RESIDENT_VITALS_CARRY_MS {
        return false;
    }
    if let Some(obs_now) = eval_obs_now_ms {
        if obs_now.saturating_sub(res_captured_ms) > RESIDENT_VITALS_CARRY_MS {
            return false;
        }
    }
    if let Some(cur) = current_host_ms {
        match recorded_host_ms {
            Some(rec) if cur.saturating_sub(rec) <= RESIDENT_VITALS_CARRY_MS => {}
            Some(_) => return false,
            None if strict_host_clock => return false,
            None => {}
        }
    }
    true
}

/// RAII wrapper ensuring Win32 `HANDLE` values (pipe and manual-reset event handles) are
/// always closed on every normal and error exit path.
#[cfg(windows)]
struct OwnedWinHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for OwnedWinHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != windows::Win32::Foundation::INVALID_HANDLE_VALUE {
            // SAFETY: `self.0` was created by `CreateNamedPipeW` or `CreateEventW`, is owned
            // exclusively by this guard, and is closed exactly once on drop.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

/// Overlapped Win32 named-pipe byte stream implementing [`Read`] and [`Write`] via explicit
/// `OVERLAPPED` + `GetOverlappedResult` calls (required because synchronous `std::fs::File`
/// I/O is invalid on handles opened with `FILE_FLAG_OVERLAPPED`).
#[cfg(windows)]
struct OverlappedPipeStream<'a> {
    pipe: windows::Win32::Foundation::HANDLE,
    event: windows::Win32::Foundation::HANDLE,
    stop_file: Option<&'a Path>,
}

#[cfg(windows)]
impl<'a> OverlappedPipeStream<'a> {
    fn wait_overlapped(
        &self,
        overlapped: &windows::Win32::System::IO::OVERLAPPED,
        interruptible: bool,
    ) -> std::io::Result<usize> {
        use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows::Win32::System::Threading::WaitForSingleObject;
        use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult};

        if interruptible && self.stop_file.is_some() {
            loop {
                if self.stop_file.is_some_and(Path::exists) {
                    // SAFETY: `self.pipe` is a valid live handle and `overlapped` remains pinned
                    // on our stack until `GetOverlappedResult(..., true)` observes completion/cancel.
                    unsafe {
                        let _ = CancelIoEx(self.pipe, Some(overlapped as *const _));
                        let mut ignored = 0u32;
                        let _ = GetOverlappedResult(self.pipe, overlapped, &mut ignored, true);
                    }
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "stop-file observed while reading pipe request",
                    ));
                }
                // SAFETY: `self.event` is a valid manual-reset event handle owned for the lifetime
                // of `OverlappedPipeStream`.
                let wait = unsafe { WaitForSingleObject(self.event, PIPE_STOP_POLL_INTERVAL_MS) };
                if wait == WAIT_OBJECT_0 {
                    break;
                } else if wait == WAIT_TIMEOUT {
                    continue;
                } else {
                    // SAFETY: Cancel pending I/O and await completion before unwinding `overlapped`.
                    unsafe {
                        let _ = CancelIoEx(self.pipe, Some(overlapped as *const _));
                        let mut ignored = 0u32;
                        let _ = GetOverlappedResult(self.pipe, overlapped, &mut ignored, true);
                    }
                    return Err(std::io::Error::other(format!(
                        "WaitForSingleObject failed: {wait:?}"
                    )));
                }
            }
        }

        let mut transferred = 0u32;
        // SAFETY: `self.pipe` and `overlapped` are valid; `bWait = true` blocks until the
        // overlapped operation has completed and populated `transferred`.
        match unsafe { GetOverlappedResult(self.pipe, overlapped, &mut transferred, true) } {
            Ok(()) => Ok(transferred as usize),
            Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => Ok(0),
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    }
}

#[cfg(windows)]
impl Read for OverlappedPipeStream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_IO_PENDING};
        use windows::Win32::Storage::FileSystem::ReadFile;
        use windows::Win32::System::Threading::ResetEvent;
        use windows::Win32::System::IO::OVERLAPPED;

        if buf.is_empty() {
            return Ok(0);
        }
        // SAFETY: `self.event` is a valid manual-reset event handle.
        let _ = unsafe { ResetEvent(self.event) };
        let mut overlapped = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `self.pipe` is a live overlapped named-pipe handle, `buf` is valid writable
        // memory, and `overlapped` remains alive on this stack frame until `wait_overlapped`
        // completes or cancels the I/O.
        match unsafe { ReadFile(self.pipe, Some(buf), None, Some(&mut overlapped)) } {
            Ok(()) => self.wait_overlapped(&overlapped, false),
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                self.wait_overlapped(&overlapped, true)
            }
            Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => Ok(0),
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    }
}

#[cfg(windows)]
impl Write for OverlappedPipeStream<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        use windows::Win32::Foundation::ERROR_IO_PENDING;
        use windows::Win32::Storage::FileSystem::WriteFile;
        use windows::Win32::System::Threading::ResetEvent;
        use windows::Win32::System::IO::OVERLAPPED;

        if buf.is_empty() {
            return Ok(0);
        }
        // SAFETY: `self.event` is a valid manual-reset event handle.
        let _ = unsafe { ResetEvent(self.event) };
        let mut overlapped = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `self.pipe` is a live overlapped named-pipe handle, `buf` is valid readable
        // memory, and `overlapped` remains alive until `wait_overlapped` completes the write.
        match unsafe { WriteFile(self.pipe, Some(buf), None, Some(&mut overlapped)) } {
            Ok(()) => self.wait_overlapped(&overlapped, false),
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                self.wait_overlapped(&overlapped, false)
            }
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Creates a Windows named-pipe instance (`CreateNamedPipeW` with `FILE_FLAG_OVERLAPPED`)
/// and serves at most one client request, returning `Ok(true)` if a request was executed or
/// `Ok(false)` if `stop_file` appeared before the request could execute.
///
/// Guarantees quiescent shutdown without a wake-up client and strictly prevents executing
/// any command once `stop_file` exists.
#[cfg(windows)]
pub fn serve_single_named_pipe_request_until<F: FnMut(&str) -> String>(
    pipe_name: &str,
    stop_file: Option<&Path>,
    mut handler: F,
) -> Result<bool, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Storage::FileSystem::{
        FlushFileBuffers, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    if stop_file.is_some_and(Path::exists) {
        return Ok(false);
    }

    // SAFETY: Creating an unnamed manual-reset Win32 event with default security attributes.
    let event = OwnedWinHandle(
        unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| format!("CreateEventW({pipe_name}): {e}"))?,
    );

    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 buffer valid for the duration of `CreateNamedPipeW`.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            MAX_FRAME_BYTES as u32,
            MAX_FRAME_BYTES as u32,
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        return Err(format!("CreateNamedPipeW({pipe_name}) failed"));
    }
    let pipe_guard = OwnedWinHandle(handle);

    let mut overlapped = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    // SAFETY: `pipe_guard.0` is an overlapped named-pipe handle and `overlapped` remains alive
    // on this stack frame until either synchronous completion or `GetOverlappedResult`.
    if let Err(e) = unsafe { ConnectNamedPipe(pipe_guard.0, Some(&mut overlapped)) } {
        if e.code() == ERROR_PIPE_CONNECTED.to_hresult() {
            // Win32 contract: client connected between `CreateNamedPipeW` and `ConnectNamedPipe`.
        } else if e.code() == ERROR_IO_PENDING.to_hresult() {
            loop {
                if stop_file.is_some_and(Path::exists) {
                    // SAFETY: Cancel pending accept and wait for cancellation completion before
                    // dropping stack-owned `overlapped`; disconnect in case a client raced in.
                    unsafe {
                        let _ = CancelIoEx(pipe_guard.0, Some(&overlapped as *const _));
                        let mut ignored = 0u32;
                        let _ = GetOverlappedResult(pipe_guard.0, &overlapped, &mut ignored, true);
                        let _ = DisconnectNamedPipe(pipe_guard.0);
                    }
                    return Ok(false);
                }
                // SAFETY: `event.0` is a valid manual-reset event handle owned by `event`.
                let wait = unsafe { WaitForSingleObject(event.0, PIPE_STOP_POLL_INTERVAL_MS) };
                if wait == WAIT_OBJECT_0 {
                    let mut transferred = 0u32;
                    // SAFETY: `event.0` was signaled for `overlapped`; harvest final status.
                    unsafe {
                        GetOverlappedResult(pipe_guard.0, &overlapped, &mut transferred, false)
                    }
                    .map_err(|err| format!("ConnectNamedPipe({pipe_name}): {err}"))?;
                    break;
                } else if wait == WAIT_TIMEOUT {
                    continue;
                } else {
                    // SAFETY: Cancel pending accept and await completion before unwinding `overlapped`.
                    unsafe {
                        let _ = CancelIoEx(pipe_guard.0, Some(&overlapped as *const _));
                        let mut ignored = 0u32;
                        let _ = GetOverlappedResult(pipe_guard.0, &overlapped, &mut ignored, true);
                    }
                    return Err(format!("WaitForSingleObject({pipe_name}) failed: {wait:?}"));
                }
            }
        } else {
            return Err(format!("ConnectNamedPipe({pipe_name}): {e}"));
        }
    }

    // Fail-closed post-stop gate: never read or execute a command if `stop_file` appeared before
    // or concurrently with client connection.
    if stop_file.is_some_and(Path::exists) {
        // SAFETY: `pipe_guard.0` is a connected pipe handle; disconnect immediately without replying.
        unsafe {
            let _ = DisconnectNamedPipe(pipe_guard.0);
        }
        return Ok(false);
    }

    let mut stream = OverlappedPipeStream {
        pipe: pipe_guard.0,
        event: event.0,
        stop_file,
    };
    let req_bytes = match read_frame(&mut stream) {
        Ok(bytes) => bytes,
        Err(err) if stop_file.is_some_and(Path::exists) => {
            // SAFETY: Disconnect cleanly when `stop_file` interrupted a pending client read.
            unsafe {
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            let _ = err;
            return Ok(false);
        }
        Err(err) => {
            // SAFETY: Disconnect broken/malformed client session before returning the frame error.
            unsafe {
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            return Err(err);
        }
    };

    if stop_file.is_some_and(Path::exists) {
        // SAFETY: `stop_file` appeared before handler execution; disconnect without mutating host.
        unsafe {
            let _ = DisconnectNamedPipe(pipe_guard.0);
        }
        return Ok(false);
    }

    let req_str = match std::str::from_utf8(&req_bytes) {
        Ok(s) => s,
        Err(e) => {
            // SAFETY: Disconnect broken/non-UTF8 client session before returning the frame error.
            unsafe {
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            return Err(format!("utf8 request frame: {e}"));
        }
    };
    let resp = handler(req_str);
    let res = write_frame(&mut stream, resp.as_bytes());
    // SAFETY: `pipe_guard.0` is a live named-pipe handle; `FlushFileBuffers` waits until the
    // client drains the response before `DisconnectNamedPipe` tears down the pipe session.
    unsafe {
        if res.is_ok() {
            let _ = FlushFileBuffers(pipe_guard.0);
        }
        let _ = DisconnectNamedPipe(pipe_guard.0);
    }
    res.map(|()| true)
}

/// Creates a Windows named-pipe instance (`CreateNamedPipeW`) and serves one client request
/// before disconnecting cleanly.
#[cfg(windows)]
pub fn serve_single_named_pipe_request<F: FnMut(&str) -> String>(
    pipe_name: &str,
    handler: F,
) -> Result<(), String> {
    serve_single_named_pipe_request_until(pipe_name, None, handler).map(|_| ())
}

/// Accepts one client connection on `pipe_name` and serves a persistent framed duplex request
/// stream over that open handle until the client disconnects cleanly, `handler` signals session
/// termination (`keep_open == false`, e.g. `{"command":"stop"}`), or `stop_file` appears.
///
/// Eliminates the `CreateNamedPipeW` / `ConnectNamedPipe` / `DisconnectNamedPipe` kernel churn and
/// transient `ERROR_FILE_NOT_FOUND` / `ERROR_PIPE_BUSY` races during 60 Hz persistent client loops
/// while remaining 100% wire-compatible with single-request clients that close after one reply.
#[cfg(windows)]
pub fn serve_persistent_named_pipe_session_until<F: FnMut(&str) -> (String, bool)>(
    pipe_name: &str,
    stop_file: Option<&Path>,
    mut handler: F,
) -> Result<bool, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Storage::FileSystem::{
        FlushFileBuffers, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    if stop_file.is_some_and(Path::exists) {
        return Ok(false);
    }

    // SAFETY: Creating an unnamed manual-reset Win32 event with default security attributes.
    let event = OwnedWinHandle(
        unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| format!("CreateEventW({pipe_name}): {e}"))?,
    );

    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 buffer valid for the duration of `CreateNamedPipeW`.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            MAX_FRAME_BYTES as u32,
            MAX_FRAME_BYTES as u32,
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        return Err(format!("CreateNamedPipeW({pipe_name}) failed"));
    }
    let pipe_guard = OwnedWinHandle(handle);

    let mut overlapped = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    // SAFETY: `pipe_guard.0` is an overlapped named-pipe handle and `overlapped` remains alive
    // on this stack frame until either synchronous completion or `GetOverlappedResult`.
    if let Err(e) = unsafe { ConnectNamedPipe(pipe_guard.0, Some(&mut overlapped)) } {
        if e.code() == ERROR_PIPE_CONNECTED.to_hresult() {
            // Client connected between `CreateNamedPipeW` and `ConnectNamedPipe`.
        } else if e.code() == ERROR_IO_PENDING.to_hresult() {
            loop {
                if stop_file.is_some_and(Path::exists) {
                    // SAFETY: Cancel pending accept and wait for completion before dropping `overlapped`.
                    unsafe {
                        let _ = CancelIoEx(pipe_guard.0, Some(&overlapped as *const _));
                        let mut ignored = 0u32;
                        let _ = GetOverlappedResult(pipe_guard.0, &overlapped, &mut ignored, true);
                        let _ = DisconnectNamedPipe(pipe_guard.0);
                    }
                    return Ok(false);
                }
                // SAFETY: `event.0` is a valid manual-reset event handle owned by `event`.
                let wait = unsafe { WaitForSingleObject(event.0, PIPE_STOP_POLL_INTERVAL_MS) };
                if wait == WAIT_OBJECT_0 {
                    let mut transferred = 0u32;
                    // SAFETY: `event.0` was signaled for `overlapped`; harvest final status.
                    unsafe {
                        GetOverlappedResult(pipe_guard.0, &overlapped, &mut transferred, false)
                    }
                    .map_err(|err| format!("ConnectNamedPipe({pipe_name}): {err}"))?;
                    break;
                } else if wait == WAIT_TIMEOUT {
                    continue;
                } else {
                    // SAFETY: Cancel pending accept and await completion before unwinding `overlapped`.
                    unsafe {
                        let _ = CancelIoEx(pipe_guard.0, Some(&overlapped as *const _));
                        let mut ignored = 0u32;
                        let _ = GetOverlappedResult(pipe_guard.0, &overlapped, &mut ignored, true);
                    }
                    return Err(format!("WaitForSingleObject({pipe_name}) failed: {wait:?}"));
                }
            }
        } else {
            return Err(format!("ConnectNamedPipe({pipe_name}): {e}"));
        }
    }

    if stop_file.is_some_and(Path::exists) {
        // SAFETY: `pipe_guard.0` is a connected pipe handle; disconnect immediately without replying.
        unsafe {
            let _ = DisconnectNamedPipe(pipe_guard.0);
        }
        return Ok(false);
    }

    let mut stream = OverlappedPipeStream {
        pipe: pipe_guard.0,
        event: event.0,
        stop_file,
    };
    let mut served_any = false;
    loop {
        if stop_file.is_some_and(Path::exists) {
            // SAFETY: Disconnect cleanly when `stop_file` appears between framed requests.
            unsafe {
                if served_any {
                    let _ = FlushFileBuffers(pipe_guard.0);
                }
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            return Ok(served_any);
        }
        let req_bytes = match read_frame(&mut stream) {
            Ok(bytes) => bytes,
            Err(_) if stop_file.is_some_and(Path::exists) => {
                // SAFETY: Disconnect cleanly when `stop_file` interrupted a pending client read.
                unsafe {
                    let _ = DisconnectNamedPipe(pipe_guard.0);
                }
                return Ok(served_any);
            }
            Err(err) if served_any && err.starts_with("read frame len:") => {
                // Clean client disconnect at frame boundary after >= 1 completed request(s).
                // SAFETY: Disconnect completed client pipe session cleanly.
                unsafe {
                    let _ = DisconnectNamedPipe(pipe_guard.0);
                }
                return Ok(true);
            }
            Err(err) => {
                // SAFETY: Disconnect broken/malformed client session before returning frame error.
                unsafe {
                    let _ = DisconnectNamedPipe(pipe_guard.0);
                }
                return Err(err);
            }
        };
        if stop_file.is_some_and(Path::exists) {
            // SAFETY: `stop_file` appeared before handler execution; disconnect without mutating host.
            unsafe {
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            return Ok(served_any);
        }
        let req_str = match std::str::from_utf8(&req_bytes) {
            Ok(s) => s,
            Err(e) => {
                // SAFETY: Disconnect broken/non-UTF8 client session before returning frame error.
                unsafe {
                    let _ = DisconnectNamedPipe(pipe_guard.0);
                }
                return Err(format!("utf8 request frame: {e}"));
            }
        };
        let (resp, keep_open) = handler(req_str);
        if let Err(err) = write_frame(&mut stream, resp.as_bytes()) {
            // SAFETY: Disconnect broken client pipe session on write error.
            unsafe {
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            return Err(err);
        }
        served_any = true;
        if !keep_open {
            // SAFETY: Flush final reply before disconnecting when handler signaled stop.
            unsafe {
                let _ = FlushFileBuffers(pipe_guard.0);
                let _ = DisconnectNamedPipe(pipe_guard.0);
            }
            return Ok(true);
        }
    }
}

#[cfg(windows)]
#[path = "resident_observations.rs"]
mod resident_observations;

/// Returns `true` only for per-client frame/disconnect errors (such as a caller closing the pipe
/// before reading its reply, or sending a malformed/oversize/non-UTF8 frame) so the persistent
/// server loop recovers cleanly while server-bind failures (`CreateNamedPipeW`, `CreateEventW`)
/// still fail closed (`P-21`).
#[cfg(windows)]
fn is_recoverable_client_pipe_error(err: &str) -> bool {
    err.starts_with("read frame ")
        || err.starts_with("write frame ")
        || err.starts_with("flush frame ")
        || err.starts_with("frame len ")
        || err.starts_with("utf8 request frame:")
}

/// Runs a persistent named-pipe server loop until `host.is_stopped()` or `stop_file` appears.
#[cfg(windows)]
pub fn serve_named_pipe_loop(
    pipe_name: &str,
    stop_file: Option<&Path>,
    host: &mut RustJobDeckHost,
) -> Result<(), String> {
    while !host.is_stopped() && !stop_file.is_some_and(Path::exists) {
        match serve_persistent_named_pipe_session_until(pipe_name, stop_file, |req| {
            let now_ms = host.effective_host_ms(0).unwrap_or(0);
            let resp = host.handle_command(req, now_ms);
            (resp, !host.is_stopped())
        }) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) if is_recoverable_client_pipe_error(&e) => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Resident executable entry point. Its bootstrap owns the process-lifetime read worker.
#[cfg(windows)]
pub fn serve_resident_named_pipe_loop(
    pipe_name: &str,
    stop_file: Option<&Path>,
    host: &mut RustJobDeckHost,
    start_reader: impl FnOnce(Box<dyn FnOnce() + Send>),
) -> Result<(), String> {
    let db_path = host.data_root.join("resident-observations.sqlite");
    let mut store = resident_observations::Store::open(&db_path)?;
    store.restore_marks(&mut host.data_server.categorized)?;
    let reader =
        rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
    let endpoint = format!("{pipe_name}-observations");
    let reader_stop = stop_file.map(Path::to_path_buf);
    // The listener has the same process lifetime as --serve-pipe and also observes `stop_file`.
    // No input lease is acquired here.
    start_reader(Box::new(move || {
        while !reader_stop.as_deref().is_some_and(Path::exists) {
            match serve_single_named_pipe_request_until(&endpoint, reader_stop.as_deref(), |raw| {
                let req = serde_json::from_str(raw).unwrap_or(serde_json::Value::Null);
                resident_observations::read(&reader, &req)
                    .unwrap_or_else(|e| serde_json::json!({"ok":false,"error":e}))
                    .to_string()
            }) {
                Ok(false) => break,
                Ok(true) | Err(_) => continue,
            }
        }
    }));
    let resident_mask = maelstrom_core::data_service::DataTopicMask(
        (maelstrom_core::data_service::DataTopic::Context as u32)
            | (maelstrom_core::data_service::DataTopic::Resources as u32)
            | (maelstrom_core::data_service::DataTopic::Actions as u32)
            | (maelstrom_core::data_service::DataTopic::Governance as u32),
    );
    let updates = host.subscribe_data_topics(resident_mask);
    if let Ok(initial) = updates.try_recv() {
        if let Ok(v) = serde_json::to_value(initial) {
            store.seed_revisions(&v);
        }
    }
    while !host.is_stopped() {
        if stop_file.is_some_and(|p| p.exists()) {
            break;
        }
        let mut fatal = None;
        let served_res = serve_persistent_named_pipe_session_until(pipe_name, stop_file, |raw| {
            let req: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
            if req["command"] == "observe-label-once" {
                let reply = store
                    .arm(&req)
                    .unwrap_or_else(|e| serde_json::json!({"ok":false,"error":e}))
                    .to_string();
                return (reply, !host.is_stopped());
            }
            let now_ms = host.effective_host_ms(0).unwrap_or(0);
            let result = host.handle_command(raw, now_ms);
            host.sync_host_governance();
            for update in updates.try_iter() {
                if let Err(e) = serde_json::to_value(update)
                    .map_err(|e| e.to_string())
                    .and_then(|v| store.publish(v))
                {
                    fatal = Some(e.clone());
                    return (serde_json::json!({"ok":false,"error":e}).to_string(), false);
                }
            }
            (result, !host.is_stopped())
        });
        if let Some(e) = fatal {
            return Err(e);
        }
        match served_res {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) if is_recoverable_client_pipe_error(&e) => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Pipe-managed topic subscriber entry with a single-item lookahead slot so paginated
/// `data-poll-subscriber` calls compute `truncated` accurately without discarding the
/// next notification when a slow reader reaches `MAX_POLL_NOTIFICATIONS`.
struct PipeSubscriberEntry {
    registration_id: u64,
    mask: maelstrom_core::data_service::DataTopicMask,
    receiver: std::sync::mpsc::Receiver<maelstrom_core::data_service::CategorizedDataSnapshot>,
    /// Lookahead snapshot peeked at the page boundary; always drained first on the next poll
    /// to preserve strict FIFO delivery with zero dropped sequence numbers.
    peeked: Option<maelstrom_core::data_service::CategorizedDataSnapshot>,
}

/// Holds either the data-directory lease (offline/isolated tests) or the shared per-user
/// + data-directory [`crate::user_input_lease::UserInputLease`] (live resident hosts).
enum HostInputLease {
    DataOnly(crate::input_lease::OsGameInputLease),
    SharedUser(crate::user_input_lease::UserInputLease),
}

impl HostInputLease {
    fn owner(&self) -> &str {
        match self {
            Self::DataOnly(l) => l.owner(),
            Self::SharedUser(l) => l.owner(),
        }
    }

    fn shares_user_lease(&self) -> bool {
        match self {
            Self::DataOnly(_) => false,
            Self::SharedUser(l) => l.shares_user_lease(),
        }
    }

    /// Writes the session end into the shared holder record (no-op for a data-only lease).
    fn note_session_until(&self, until_unix_ms: Option<u64>) {
        if let Self::SharedUser(l) = self {
            l.note_session_until(until_unix_ms);
        }
    }

    fn release(self) -> Result<(), String> {
        match self {
            Self::DataOnly(l) => l.release(),
            Self::SharedUser(l) => l.release(),
        }
    }
}

/// A session hold: one owner keeps the game for a bounded window across its per-batch
/// `lease-release` calls. Between batches the lease is parked here (`self.lease` is None, so
/// nothing dispatches) but its locks stay taken, so no other client of this host and no other
/// host can drive the game until the owner ends the session or it expires. Expiry is checked
/// on every lease command with the host clock; an idle host keeps the hold until its next
/// command or until it stops, which also drops the lock.
struct SessionHold {
    owner: String,
    /// Host-clock ms (`handle_command`'s `now_ms`) after which the hold lapses.
    until_ms: u64,
    /// The lease while no batch is running; None while the owner holds it in `self.lease`.
    parked: Option<HostInputLease>,
}

/// `provides_data` adapter-hook id a pack declares to have the loop track creatures on screen
/// against the superflat background (`entity_sight`).
pub const CREATURE_SIGHT_PROVIDER: &str = "entity_sight.superflat";

/// A skeleton reading older than this leaves the tag table. Foveated sensors re-read a calm
/// region only every few hundred ms and reuse the cached value in between, so 2 s keeps a
/// steady reading present while a sensor that stopped (pack switch, window gone) drops out
/// within a couple of seconds.
pub const SKELETON_READING_MAX_AGE_MS: u64 = 2_000;

/// Longest session one `lease-acquire` may ask for (30 min); the owner renews by asking again.
const MAX_SESSION_HOLD_MS: u64 = 30 * 60 * 1000;

/// Stateful native Rust `JobDeckHost` command router backed by `DurableOperationScheduler`,
/// `UserInputLease`/`OsGameInputLease`, persistent `FailSafeInputActuator`, `DispatchSupervisor`,
/// `LlHookSharedState`, `WgcWindowCapturer`, and `MaelstromMcpServer`
/// (Observe-by-default; explicit pause/stop latches never auto-clear).
pub struct RustJobDeckHost {
    data_root: std::path::PathBuf,
    /// Optional constructor-injected LocalAppData directory so live resident hosts share the
    /// per-user `<LocalAppData>\Maelstrom\session-locks\game-input.lock` with standalone live runs.
    user_lease_root: Option<std::path::PathBuf>,
    scheduler: crate::operation_scheduler::DurableOperationScheduler,
    mcp: crate::mcp_host::MaelstromMcpServer,
    deck: Vec<String>,
    connected_hwnd: Option<u64>,
    preflight_owner: Option<(u64, u32)>,
    selected_workspace: Option<String>,
    /// Marionette `mem-scan` state: the scanned process id and the addresses still matching.
    mem_scan: Option<(u32, Vec<u64>)>,
    /// Marionette `mem-scan entities`: the process id and the located first hitbox record,
    /// reused while it still holds a valid record.
    entity_array: Option<(u32, u64)>,
    /// Marionette `mem-scan values`: the process id and each candidate's address and last value.
    mem_values: Option<(u32, Vec<(u64, f32)>)>,
    /// In-memory cache of `(slug, AdapterManifest, Option<hud-calib.json raw>)` for the selected
    /// workspace so 60 Hz `run_bounded_tick` calls avoid reparsing `manifest.json` and
    /// `hud-calib.json` from disk every frame. Invalidated on workspace selection/pin/promote.
    cached_pack: Option<(
        String,
        maelstrom_core::adapter_manifest::AdapterManifest,
        Option<String>,
    )>,
    audio_loopback_pid: Option<u32>,
    audio_ring: std::sync::Arc<std::sync::Mutex<crate::wasapi_loopback::ProcessAudioRing>>,
    #[cfg(windows)]
    audio_pump: Option<crate::wasapi_loopback::WasapiLoopbackPump>,
    ll_hook_state: std::sync::Arc<crate::ll_input_hooks::LlHookSharedState>,
    lease: Option<HostInputLease>,
    /// Session hold across per-batch releases; see [`SessionHold`].
    session_hold: Option<SessionHold>,
    /// Monotonically increasing lease generation for exact-generation revocation (`P-38` / `P-39`).
    lease_generation: u64,
    /// Persistent fail-safe live actuator (`SendInputScanCodeBackend` tagged with
    /// `MAELSTROM_LL_EXEMPT_TAG` on Windows) so held-key tracking, relative mouse look, and
    /// emergency cleanup persist across commands instead of throwing away state per call.
    live_actuator: crate::safe_input_actuator::FailSafeInputActuator,
    /// Deterministic dispatch gate mirrored alongside host pause/stop/takeover latches.
    dispatch_supervisor: maelstrom_core::dispatch_supervisor::DispatchSupervisor,
    /// Stable FNV-1a hash of the last executed host action kind (used for HDC/SOM encoding so
    /// repeated static screens converge instead of hashing a monotonically increasing tick counter).
    last_action_hash: u64,
    #[cfg(windows)]
    wgc_capturer: Option<crate::wgc_capture::WgcWindowCapturer>,
    active_onboard: Option<maelstrom_core::onboard_packet::OnboardSessionReport>,
    foveated_sensors: crate::adapter_sensors::FoveatedSensorSupervisor,
    fn_router: maelstrom_core::operation_envelope::FunctionRequestRouter,
    plc_supervisor: maelstrom_core::plc_watchdog_supervisor::CardScanSupervisor,
    shadow_observer: maelstrom_core::maelstrom_vm::ShadowObserver,
    multi_radix_frame: Box<maelstrom_core::multi_radix_frame::MultiRadixStateFrame>,
    ca_grid: Box<maelstrom_core::multi_radix_frame::CaRefractoryGrid64x64>,
    aer_tracker: Box<maelstrom_core::delta_vision::AerVisionTracker>,
    target_tracker: maelstrom_reflex::ByteTrackAssociator,
    /// (pack slug, declares the creature-sight provider): cached per selected pack.
    creature_sight_pack: Option<(String, bool)>,
    /// The selected pack's skeleton world, kept across ticks so mounts hold their latest
    /// reading: (pack slug, world, or `None` when that pack's lexicon failed to load, so a bad
    /// pack is not re-read every tick).
    skeleton_world: Option<(
        String,
        Option<maelstrom_core::native_lexicon::ShadowEcsWorld>,
    )>,
    /// Host-owned tag table the ladder reads. Each tick replaces its skeleton (soft-path) tags
    /// with the world's fresh readings; see `step_skeleton`.
    skeleton_tags: maelstrom_core::tag_db::TagDatabase,
    card_stack: maelstrom_core::card_stack::StackResolver,
    ternary_som: Box<maelstrom_core::ternary_hdc::OnlineTernarySom>,
    cms_sketch: Box<maelstrom_core::ternary_hdc::CountMinSketch4x256>,
    diff_lineage: maelstrom_core::differential_lineage::DifferentialFactView,
    cycle_breaker: maelstrom_core::intelligence_ladder::DiagnosticCycleBreaker,
    frame_pool: maelstrom_reflex::loaned_frame_pool::LoanedFramePool,
    pgs_closed_loop: maelstrom_core::anytime_budget::StageTimingProfile,
    hardware_profile: maelstrom_core::hardware_profile::HardwareProfile,
    autoscale_plan: maelstrom_core::hardware_profile::AutoScalePlan,
    content_gate_mode: maelstrom_core::privacy_gate::ContentGateMode,
    egress_policy: maelstrom_core::privacy_gate::EgressPolicy,
    data_server: crate::data_server::MaelstromDataServer,
    /// Bounded registry of pipe-managed topic subscribers (capped at 32) allowing external
    /// callers over `--serve-pipe` to verify actual pushed subscriber notification counts.
    pipe_subscribers: std::collections::BTreeMap<String, PipeSubscriberEntry>,
    /// Bounded registry of stateful multi-tick W101 fetch-quest planners keyed by
    /// `correlation_id` (capped at 32) so sequential `w101-fetch-quest-plan-step` calls
    /// preserve step budgets, loop-guard counts, and `VerifyJournalAdvance` state.
    #[cfg(feature = "w101-builtin")]
    fetch_quest_sessions:
        std::collections::BTreeMap<String, maelstrom_w101::fetch_quest_planner::FetchQuestPlanner>,
    recording_provider: Option<maelstrom_core::recording_env::RecordedEncounterProvider>,
    paused: bool,
    stopped: bool,
    step_counter: u64,
    /// Orders published sensor evaluations. Separate from `step_counter`, which `status`
    /// reports as executed steps; reading sensors executes none.
    sensor_publish_seq: u64,
    /// Optional constructor-injected monotonic host clock (milliseconds) wired by live bootstrap
    /// entrypoints (`--serve-pipe`, `--run-host`) so resident vitals expire after 5 s of wall time
    /// even when no newer frame arrives and callers omit `now_ms` (audit E-010).
    host_clock_ms: Option<Box<dyn Fn() -> u64 + Send + Sync>>,
    /// Optional constructor-injected monotonic host clock (microseconds) for measuring actual
    /// stage durations in `run_bounded_tick` instead of hardcoded constants (audit E-015c).
    host_clock_us: Option<Box<dyn Fn() -> u64 + Send + Sync>>,
    /// Optional injected Unix-epoch millisecond clock. Observation timestamps are wall time, so
    /// `snapshot` needs it to stop labelling an old observation fresh.
    host_wall_ms: Option<Box<dyn Fn() -> u64 + Send + Sync>>,
    /// Host monotonic timestamp recorded when the current resident `observed_vitals` arrived.
    vitals_recorded_host_ms: Option<u64>,
    /// Most recent provenance-bound adapter context facts projected into `snapshot` bridge aliases.
    bridge_context_observation: Option<BridgeObservedContext>,
    /// Persistent `Calibrate` / `Play` trial tally and stall ledger (`PROP-HOST-CALIBRATION-RUNNER-01`, `P-48`).
    calibration_ledger: crate::calibration_runner::HostCalibrationLedger,
    /// Active 5-stage zero-prior commissioning state machine (`PROP-AUTONOMOUS-COMMISSIONING-01`).
    onboarding_fsm: Option<maelstrom_core::engine_profiler::OnboardingFsm>,
    /// Fixed-arena Quotiented Action-Conditioned Markov Troubleshooter (`PROP-GAMER-MARKOV-BRAIN-01`).
    markov_brain: Box<maelstrom_core::markov_troubleshooter::MarkovTroubleshooter>,
    /// 2-axis H-Bridge `WASD` Sigma-Delta modulator (`PROP-WASD-SIGMADELTA-01`).
    wasd_modulator: maelstrom_core::wasd_modulator::WasdSigmaDeltaModulator,
    /// View-C `8 × 3` directional inertia/slip pre-warper (`PROP-WASD-SIGMADELTA-01`).
    directional_bias: Box<maelstrom_core::wasd_modulator::DirectionalBiasTable>,
    /// Unified Executive Operating-State Machine (`PROP-EXECUTIVE-CONSOLIDATION-01`).
    executive: Box<maelstrom_core::executive_state::HostExecutive>,
}

/// Provenance-bound context facts (`zone`, `in_combat`, `position`) captured in a single
/// validated adapter snapshot so `build_bridge_snapshot_result` never launders an older
/// provider's facts under a newer sibling provider's `observedUtc` (for example when
/// `evaluate-sensors` merges an OCR prompt patch seconds later).
struct BridgeObservedContext {
    identity: maelstrom_core::data_service::ObservationIdentity,
    zone: Option<String>,
    in_combat: Option<bool>,
    position: Option<[f64; 3]>,
}

/// Wire envelope schema version shared by the native C# `JobDeckWire` host, the Rust resident
/// `RustJobDeckHost`, and read-only `maelstrom-bridge` diagnostic clients (`RUST-BRIDGE-RESIDENT`).
pub const WIRE_SCHEMA_VERSION: i32 = 1;

/// Freshness window advertised in `snapshot`; `maelstrom-bridge` applies the same 2 s limit.
const BRIDGE_FRESHNESS_MS: u64 = 2_000;

/// Canonical fact alias identifiers surfaced in the `snapshot` bridge `result.unavailable` list
/// whenever a fresh, target-attributed observation is absent.
const BRIDGE_FACT_IDS: &[&str] = &[
    "nativeIdle",
    "combat.active",
    "zone.name",
    "position.x",
    "position.y",
    "position.z",
    "health",
    "health.max",
    "mana",
    "mana.max",
    "energy",
    "energy.max",
    "potions",
    "potions.max",
    "gold.current",
    "wizard.level",
];

/// Formats a Unix-epoch millisecond observation timestamp as strict 24-byte ASCII RFC-3339 UTC
/// (`YYYY-MM-DDTHH:MM:SS.mmmZ`) compatible with `maelstrom_bridge::parse_utc`.
///
/// Fails closed (`None`) on `0`, `i64` overflow, or timestamps outside calendar years `1970..=9999`.
fn format_epoch_ms_rfc3339_utc(ms: u64) -> Option<String> {
    use chrono::Datelike;
    if ms == 0 {
        return None;
    }
    let ms_i64 = i64::try_from(ms).ok()?;
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms_i64)?;
    if !(1970..=9999).contains(&dt.year()) {
        return None;
    }
    Some(dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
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
        let initial_step_counter = scheduler.highest_prefixed_operation_seq();
        let mcp =
            crate::mcp_host::MaelstromMcpServer::with_paths(vec![], games_dir, replay_db_path);
        let (hardware_profile, autoscale_plan) = crate::hardware_probe::probe_host_autoscale_plan();
        let frame_pool = maelstrom_reflex::loaned_frame_pool::LoanedFramePool::new(
            autoscale_plan.frame_pool_slots,
            64 * 1024,
        );
        #[cfg(windows)]
        let live_actuator = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
            std::sync::Arc::new(crate::safe_input_actuator::SendInputScanCodeBackend::new(
                crate::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG,
            )),
            crate::safe_input_actuator::SafeActuatorConfig::default(),
        );
        #[cfg(not(windows))]
        let live_actuator = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
            std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default()),
            crate::safe_input_actuator::SafeActuatorConfig::default(),
        );
        let mut dispatch_supervisor = maelstrom_core::dispatch_supervisor::DispatchSupervisor::new(
            maelstrom_core::dispatch_supervisor::OperatingMode::Normal,
        );
        dispatch_supervisor.start(now_ms as f64);
        Ok(Self {
            data_root: data_root.to_path_buf(),
            user_lease_root: None,
            scheduler,
            mcp,
            deck: Vec::new(),
            connected_hwnd: None,
            preflight_owner: None,
            selected_workspace: None,
            mem_scan: None,
            entity_array: None,
            mem_values: None,
            cached_pack: None,
            audio_loopback_pid: None,
            audio_ring: std::sync::Arc::new(std::sync::Mutex::new(
                crate::wasapi_loopback::ProcessAudioRing::new(16_000, 4096),
            )),
            #[cfg(windows)]
            audio_pump: None,
            ll_hook_state: crate::ll_input_hooks::LlHookSharedState::new(
                crate::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG,
            ),
            lease: None,
            session_hold: None,
            lease_generation: 0,
            live_actuator,
            dispatch_supervisor,
            last_action_hash: 0,
            #[cfg(windows)]
            wgc_capturer: None,
            active_onboard: None,
            foveated_sensors: crate::adapter_sensors::FoveatedSensorSupervisor::default(),
            fn_router: maelstrom_core::operation_envelope::FunctionRequestRouter::default(),
            plc_supervisor: maelstrom_core::plc_watchdog_supervisor::CardScanSupervisor::default(),
            shadow_observer: maelstrom_core::maelstrom_vm::ShadowObserver::default(),
            multi_radix_frame: Box::new(
                maelstrom_core::multi_radix_frame::MultiRadixStateFrame::new(),
            ),
            ca_grid: Box::new(maelstrom_core::multi_radix_frame::CaRefractoryGrid64x64::new()),
            aer_tracker: Box::new(maelstrom_core::delta_vision::AerVisionTracker::default()),
            target_tracker: maelstrom_reflex::ByteTrackAssociator::default(),
            creature_sight_pack: None,
            skeleton_world: None,
            skeleton_tags: maelstrom_core::tag_db::TagDatabase::new(),
            card_stack: maelstrom_core::card_stack::StackResolver::new(5_000),
            ternary_som: Box::new(maelstrom_core::ternary_hdc::OnlineTernarySom::default()),
            cms_sketch: Box::new(maelstrom_core::ternary_hdc::CountMinSketch4x256::new()),
            diff_lineage: maelstrom_core::differential_lineage::DifferentialFactView::default(),
            cycle_breaker: maelstrom_core::intelligence_ladder::DiagnosticCycleBreaker::new(),
            frame_pool,
            pgs_closed_loop: maelstrom_core::anytime_budget::StageTimingProfile::new(
                "closed_loop_organs",
            ),
            hardware_profile,
            autoscale_plan,
            content_gate_mode: maelstrom_core::privacy_gate::ContentGateMode::SfwStrict,
            egress_policy: maelstrom_core::privacy_gate::EgressPolicy::LocalOnly,
            data_server: crate::data_server::MaelstromDataServer::new("wizard101"),
            pipe_subscribers: std::collections::BTreeMap::new(),
            #[cfg(feature = "w101-builtin")]
            fetch_quest_sessions: std::collections::BTreeMap::new(),
            recording_provider: None,
            paused: false,
            stopped: false,
            step_counter: initial_step_counter,
            sensor_publish_seq: 0,
            host_clock_ms: None,
            host_clock_us: None,
            vitals_recorded_host_ms: None,
            bridge_context_observation: None,
            host_wall_ms: None,
            calibration_ledger: crate::calibration_runner::HostCalibrationLedger::default(),
            onboarding_fsm: None,
            markov_brain: Box::new(
                maelstrom_core::markov_troubleshooter::MarkovTroubleshooter::new(),
            ),
            wasd_modulator: maelstrom_core::wasd_modulator::WasdSigmaDeltaModulator::default(),
            directional_bias: Box::new(
                maelstrom_core::wasd_modulator::DirectionalBiasTable::default(),
            ),
            executive: Box::new(maelstrom_core::executive_state::HostExecutive::new()),
        })
    }

    /// Injects a monotonic host millisecond clock (e.g. `Instant::now()` from binary bootstrap)
    /// used to bound resident vitals carry-over when no newer frames arrive (audit E-010).
    pub fn with_monotonic_clock<F>(mut self, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        self.host_clock_ms = Some(Box::new(clock));
        self
    }

    /// Tests only: drive live input through `backend` instead of the OS.
    #[cfg(test)]
    fn with_live_backend(
        mut self,
        backend: std::sync::Arc<dyn crate::safe_input_actuator::RawInputBackend>,
    ) -> Self {
        self.live_actuator = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
            backend,
            crate::safe_input_actuator::SafeActuatorConfig::default(),
        );
        self
    }

    /// Injects a monotonic host microsecond clock (e.g. `Instant::now()` from binary bootstrap)
    /// used to measure actual stage durations in `run_bounded_tick` (audit E-015c).
    pub fn with_monotonic_clock_us<F>(mut self, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        self.host_clock_us = Some(Box::new(clock));
        self
    }

    /// Injects a Unix-epoch millisecond clock from binary bootstrap. With it, `snapshot` withholds
    /// observations older than [`BRIDGE_FRESHNESS_MS`] or stamped in the future.
    pub fn with_wall_clock<F>(mut self, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        self.host_wall_ms = Some(Box::new(clock));
        self
    }

    /// Injects the user's `LocalAppData` directory so `"lease-acquire"` acquires the shared
    /// per-user [`crate::user_input_lease::UserInputLease`] alongside `data_root` (preventing
    /// two hosts with different data directories from driving the client concurrently).
    pub fn with_local_app_data(mut self, local_app_data: std::path::PathBuf) -> Self {
        self.user_lease_root = Some(local_app_data);
        self
    }

    /// Returns `true` if `input-recovery-required.txt` exists in `data_root` or in the
    /// configured shared per-user lease directory.
    fn recovery_notice_exists(&self) -> bool {
        if self.data_root.join("input-recovery-required.txt").exists() {
            return true;
        }
        self.user_lease_root.as_deref().is_some_and(|root| {
            crate::user_input_lease::user_lease_dir(root)
                .join("input-recovery-required.txt")
                .exists()
        })
    }

    /// Ends a session hold whose window has passed: a parked lease is dropped (releasing the
    /// shared lock and its holder record); a lease in use stays until its own release.
    fn expire_session_hold(&mut self, now_ms: u64) {
        if self
            .session_hold
            .as_ref()
            .is_some_and(|h| now_ms >= h.until_ms)
        {
            if let Some(hold) = self.session_hold.take() {
                drop(hold.parked);
            }
            if let Some(l) = self.lease.as_ref() {
                l.note_session_until(None);
            }
        }
    }

    /// Releases any keys/buttons tracked as held by this host's persistent live actuator.
    pub fn emergency_release_live_inputs(&self) {
        let _ = self
            .live_actuator
            .release_all_held(self.connected_hwnd.unwrap_or(0));
    }

    /// Verifies both internal held-input cleanup on this host's persistent live actuator and live
    /// OS key states for `vks`.
    pub fn verify_os_cleanup(&self, vks: &[u32]) -> Result<(), crate::PlatformError> {
        self.live_actuator.verify_os_cleanup(vks)
    }

    /// Evaluates a `"preflight-window"` JSON request against an injected [`crate::client_probe::ClientProcessProbe`]
    /// so offline host regression tests can verify full-SHA-256 manifest build pins (`P-13`) without
    /// spawning or touching live desktop game windows.
    pub fn evaluate_preflight_window_with_probe(
        &mut self,
        parsed: &serde_json::Value,
        probe: &dyn crate::client_probe::ClientProcessProbe,
    ) -> String {
        let hwnd = parsed
            .get("hwnd")
            .and_then(|v| v.as_u64())
            .or(self.connected_hwnd)
            .unwrap_or(0);
        if hwnd == 0 {
            return serde_json::json!({ "ok": false, "error": "invalid-hwnd" }).to_string();
        }
        let slug = parsed
            .get("slug")
            .and_then(|v| v.as_str())
            .or(self.selected_workspace.as_deref())
            .unwrap_or("");
        let manifest_res = if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
            maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw)
                .map_err(|e| format!("{e:?}"))
        } else {
            self.mcp.read_workspace_manifest(slug)
        };
        let ui_count = crate::desktop_uia::inspect_child_controls(hwnd, 8).len();
        let edge_guards = crate::win_edge_guards::inspect_window_edge_guards(hwnd);
        match manifest_res {
            Ok(m) => {
                let expected_fp = parsed
                    .get("expected_build_fingerprint")
                    .and_then(|v| v.as_str())
                    .or(m.game_build_fingerprint.as_deref())
                    .unwrap_or("");
                let rule = crate::client_probe::TargetIdentityRule {
                    expected_build_fingerprint: expected_fp.to_owned(),
                    expected_image_sha256: parsed
                        .get("expected_image_sha256")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned),
                };
                let expected_pid = parsed.get("expected_pid").map(|v| v.as_u64().unwrap_or(0));
                let result = crate::client_probe::verify_target_identity(probe, hwnd, &m, &rule)
                    .and_then(|sample| {
                        crate::client_probe::check_window_owner(
                            hwnd,
                            sample.process_id,
                            self.preflight_owner,
                            expected_pid,
                        )?;
                        Ok(sample)
                    });
                match result {
                    Ok(sample) => {
                        if !edge_guards.uipi_blocked {
                            self.preflight_owner = Some((hwnd, sample.process_id));
                        }
                        serde_json::json!({
                            "ok": !edge_guards.uipi_blocked,
                            "hwnd": hwnd,
                            "pid": sample.process_id,
                            "image_hash": sample.image_hash,
                            "ui_control_count": ui_count,
                            "edge_guards": edge_guards
                        })
                        .to_string()
                    }
                    Err(err) => serde_json::json!({
                        "ok": false,
                        "hwnd": hwnd,
                        "error": err,
                        "ui_control_count": ui_count,
                        "edge_guards": edge_guards
                    })
                    .to_string(),
                }
            }
            Err(err) => serde_json::json!({
                "ok": false,
                "hwnd": hwnd,
                "ui_control_count": ui_count,
                "error": err,
            })
            .to_string(),
        }
    }

    /// Returns the cached `(AdapterManifest, Option<hud-calib.json>)` for `selected_workspace`,
    /// populating it from disk on cache miss or workspace change.
    fn cached_or_load_selected_pack(
        &mut self,
    ) -> Option<(
        maelstrom_core::adapter_manifest::AdapterManifest,
        Option<String>,
    )> {
        let slug = self.selected_workspace.as_deref()?.to_string();
        if let Some((ref cached_slug, ref manifest, ref calib_raw)) = self.cached_pack {
            if cached_slug == &slug {
                return Some((manifest.clone(), calib_raw.clone()));
            }
        }
        let manifest = self.mcp.read_workspace_manifest(&slug).ok()?;
        let calib_raw = self.mcp.games_dir().and_then(|games_dir| {
            std::fs::read_to_string(games_dir.join(&slug).join("hud-calib.json")).ok()
        });
        self.cached_pack = Some((slug, manifest.clone(), calib_raw.clone()));
        Some((manifest, calib_raw))
    }

    fn read_host_clock_us(&self) -> Option<u64> {
        self.host_clock_us.as_ref().map(|clock| clock())
    }

    fn effective_host_ms(&self, cmd_now_ms: u64) -> Option<u64> {
        if let Some(clock) = &self.host_clock_ms {
            Some(clock())
        } else if cmd_now_ms > 0 {
            Some(cmd_now_ms)
        } else {
            None
        }
    }

    /// Subscribes an in-process consumer (scheduler, coach, recorder, HUD, or test) to the host's
    /// categorized data server without replacing or restarting the server.
    pub fn subscribe_data_topics(
        &mut self,
        mask: maelstrom_core::data_service::DataTopicMask,
    ) -> std::sync::mpsc::Receiver<maelstrom_core::data_service::CategorizedDataSnapshot> {
        self.data_server.subscribe_topics(mask)
    }

    /// Publishes host pause/stop/lease/latch governance transitions into `DataTopic::Governance`
    /// so resident observation consumers (`-observations`) and topic subscribers see live
    /// dispatch authority changes (`E-017c`).
    fn publish_host_governance(&mut self, pause_trigger: &str) {
        let next = self.host_governance(pause_trigger);
        if let Ok(encoded) = serde_json::to_string(&next) {
            let _ = self.data_server.publish_domain_json_with_delivery(
                maelstrom_core::data_service::DataTopic::Governance as u32,
                &encoded,
            );
        }
    }

    /// Corrects an already published dispatch authority that a lease release or input latch has
    /// since changed on a path that publishes nothing itself. Runs after each resident command,
    /// so a latch set between commands shows with the next one.
    fn sync_host_governance(&mut self) {
        let current = self.data_server.categorized.governance();
        if current.dispatch_state
            == maelstrom_core::data_service::GovernanceDomainState::default().dispatch_state
        {
            return;
        }
        let next = self.host_governance("HostStateSync");
        if (&next.dispatch_state, next.may_dispatch, next.explicit_latch)
            != (
                &current.dispatch_state,
                current.may_dispatch,
                current.explicit_latch,
            )
        {
            self.publish_host_governance("HostStateSync");
        }
    }

    fn host_governance(
        &self,
        pause_trigger: &str,
    ) -> maelstrom_core::data_service::GovernanceDomainState {
        use std::sync::atomic::Ordering;
        let hard_stop = self.ll_hook_state.hard_stop.load(Ordering::Acquire);
        let takeover = self.ll_hook_state.human_takeover.load(Ordering::Acquire);
        let mut next = self.data_server.categorized.governance().clone();
        next.dispatch_state = if self.stopped || hard_stop {
            "Stopped".to_string()
        } else if self.paused || takeover {
            "Paused".to_string()
        } else if self.lease.is_some() {
            "Leased".to_string()
        } else {
            "Observe".to_string()
        };
        next.pause_trigger = pause_trigger.to_string();
        next.explicit_latch = self.paused || self.stopped || hard_stop;
        next.may_dispatch = self.lease.is_some()
            && !self.paused
            && !self.stopped
            && !hard_stop
            && !takeover
            && self
                .data_server
                .categorized
                .context()
                .replay_namespace
                .is_none();
        next
    }

    /// Publishes host operation/lease action receipts into `DataTopic::Actions` so resident
    /// observation consumers (`-observations`) and topic subscribers receive live action state
    /// (`E-017c`).
    fn publish_host_action_receipt(
        &mut self,
        op_id: Option<&str>,
        action_kind: &str,
        accepted: bool,
        released: bool,
        summary: &str,
    ) {
        use std::sync::atomic::Ordering;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in action_kind.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        self.last_action_hash = h;
        let hard_stop = self.ll_hook_state.hard_stop.load(Ordering::Acquire);
        let takeover = self.ll_hook_state.human_takeover.load(Ordering::Acquire);
        let mut next = self.data_server.categorized.actions().clone();
        next.active_operation_id = op_id.map(str::to_string);
        next.active_action_kind = Some(action_kind.to_string());
        next.input_lease_held = self.lease.is_some();
        next.latches_clean = !hard_stop && !takeover;
        next.last_receipt_id = op_id.map(str::to_string);
        next.last_receipt_action = Some(action_kind.to_string());
        next.last_receipt_accepted = accepted;
        next.last_receipt_released = released;
        next.last_receipt_summary = Some(summary.to_string());
        if let Ok(encoded) = serde_json::to_string(&next) {
            let _ = self.data_server.publish_domain_json_with_delivery(
                maelstrom_core::data_service::DataTopic::Actions as u32,
                &encoded,
            );
        }
    }

    /// Deterministically discovers sandboxed `.wat`/`.wasm` sidecar modules under
    /// `<ws_dir>/sidecars/` so `adapter-select` advertises pack capabilities and
    /// `mpck-pack-workspace` pins their SHA-256 hashes into generated `.mpck` cartridges.
    fn discover_workspace_sidecars(ws_dir: &Path) -> Vec<crate::mpck_tools::WorkspaceSidecarInput> {
        let sidecars_dir = ws_dir.join("sidecars");
        let Ok(entries) = std::fs::read_dir(&sidecars_dir) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = file_name.to_ascii_lowercase();
            if lower.ends_with(".wat") || lower.ends_with(".wasm") {
                names.push(file_name.to_string());
            }
        }
        names.sort();
        names
            .into_iter()
            .filter_map(|file_name| {
                let stem = Path::new(&file_name)
                    .file_stem()
                    .and_then(|s| s.to_str())?
                    .to_string();
                if stem.is_empty() {
                    return None;
                }
                Some(crate::mpck_tools::WorkspaceSidecarInput {
                    blob_id: stem,
                    relative_path: format!("sidecars/{file_name}"),
                    license_spdx: String::from("MIT"),
                })
            })
            .collect()
    }

    /// Publishes measured sensor readings from `evaluate-sensors` into the resident
    /// `MaelstromDataServer` (`DataTopic::Context` via non-clobbering `ingest_provider_patch`,
    /// and `DataTopic::Resources` via tri-state `publish_observed_vitals`) while preserving
    /// `None` for all unobserved booleans and vitals.
    ///
    /// Only a captured frame (`frame_seq` is `Some`) is attributed to the connected game window;
    /// caller-supplied pixels carry no target.
    fn publish_sensor_readings_to_data_server(
        &mut self,
        slug: &str,
        frame_source: &str,
        frame_seq: Option<u64>,
        captured_ms: u64,
        readings: &std::collections::BTreeMap<String, crate::adapter_sensors::SensorFactValue>,
    ) -> Result<maelstrom_core::data_service::DataIngestionReceipt, String> {
        use crate::adapter_sensors::SensorFactValue;
        use maelstrom_core::data_service::{
            AdapterInternalSnapshot, ObservationIdentity, ObservedContextBooleans,
            ObservedQuestJournal,
        };

        let mut any_measured = false;
        let mut any_vital_sensor = false;
        let mut active_prompt: Option<String> = None;
        let mut quest_objective: Option<String> = None;
        let mut health_ratio: Option<f64> = None;
        let mut mana_ratio: Option<f64> = None;
        let mut energy_ratio: Option<f64> = None;

        for (fact_id, value) in readings {
            if fact_id == "vital.health_ratio"
                || fact_id == "vital.mana_ratio"
                || fact_id == "vital.energy_ratio"
            {
                any_vital_sensor = true;
            }
            match value {
                SensorFactValue::Ratio(r) => {
                    any_measured = true;
                    if fact_id == "vital.health_ratio" {
                        health_ratio = Some(*r);
                    } else if fact_id == "vital.mana_ratio" {
                        mana_ratio = Some(*r);
                    } else if fact_id == "vital.energy_ratio" {
                        energy_ratio = Some(*r);
                    }
                }
                SensorFactValue::Text(t) if !t.trim().is_empty() => {
                    any_measured = true;
                    let trimmed = t.trim().to_string();
                    if fact_id == "quest.objective" {
                        quest_objective = Some(trimmed);
                    } else if active_prompt.is_none()
                        && (fact_id.contains("prompt") || fact_id.contains("dialogue"))
                    {
                        active_prompt = Some(trimmed);
                    }
                }
                _ => {}
            }
        }

        self.sensor_publish_seq = self.sensor_publish_seq.saturating_add(1);
        let game_id = if slug.trim().is_empty() {
            "unknown"
        } else {
            slug.trim()
        };
        // Pipe requests arrive with `now_ms == 0`, so inline evaluations are ordered by sequence.
        let ts_ms = match frame_seq {
            Some(_) => captured_ms.max(1),
            None => captured_ms.max(self.sensor_publish_seq),
        };
        let obs_id = format!(
            "sensor:{}:{}:{}",
            game_id,
            frame_seq.unwrap_or(self.sensor_publish_seq),
            ts_ms
        );
        let provider_id = format!("rust-host-sensors:{frame_source}");
        let target_pid = frame_seq.and(self.preflight_owner.map(|(_, pid)| pid));
        let target_hwnd = frame_seq.and(self.connected_hwnd);
        // OCR sensor publishes objective text and exact capture timestamp while keeping
        // quest_id/stage_id/quest_title strictly None (OCR alone cannot observe stable IDs).
        let tracked_quest = quest_objective.map(|objective| ObservedQuestJournal {
            quest_id: None,
            stage_id: None,
            quest_title: None,
            objective_text: Some(objective),
            observed_ms: ts_ms,
            quest_completed: None,
            source: Some(format!("sensor:{frame_source}")),
        });

        let snapshot = if any_measured {
            AdapterInternalSnapshot {
                identity: ObservationIdentity {
                    observation_id: obs_id,
                    game_id: game_id.to_string(),
                    provider_id,
                    provider_present: true,
                    target_pid,
                    target_hwnd,
                    captured_ms: ts_ms,
                },
                zone: None,
                position: None,
                yaw_rad: None,
                booleans: ObservedContextBooleans::default(),
                active_ui_prompt: active_prompt,
                ui_node_count: 0,
                ui_tree_nodes: Vec::new(),
                inventory: None,
                tracked_quest,
                observed_vitals: None,
            }
        } else {
            AdapterInternalSnapshot::absent_provider(
                obs_id,
                game_id,
                provider_id,
                target_pid,
                target_hwnd,
                ts_ms,
            )
        };

        let receipt = self.data_server.ingest_provider_patch(snapshot)?;

        let resident_has_captured_vitals = self
            .data_server
            .categorized
            .resources()
            .observation_identity
            .as_ref()
            .is_some_and(|id| id.target_hwnd.is_some() || id.target_pid.is_some());
        if any_vital_sensor && (frame_seq.is_some() || !resident_has_captured_vitals) {
            let _ = self.data_server.publish_observed_vitals_with_identity(
                Some(receipt.identity.clone()),
                health_ratio,
                mana_ratio,
                energy_ratio,
            );
            if health_ratio.is_some() || mana_ratio.is_some() || energy_ratio.is_some() {
                self.vitals_recorded_host_ms = self.effective_host_ms(captured_ms);
            } else {
                self.vitals_recorded_host_ms = None;
            }
        }

        Ok(receipt)
    }

    /// Transactionally stages and commits knowledge tables from `ws_path` into
    /// `self.data_server` without mutating resident state or notifying subscribers on error.
    ///
    /// Enforces pack-identity binding before publishing:
    /// - `ws_path/manifest.json` must exist, parse as a valid [`AdapterManifest`], and declare
    ///   `game_id == requested game_id` (allowing valid relocated pack copies while blocking
    ///   cross-game directory spoofing such as importing `games/w101` under `dodge`/`minecraft`).
    /// - When `expected_dest_game_id` is `Some(dest)`, `requested game_id` must match `dest`.
    ///
    /// When `ws_path` is a valid workspace directory with zero knowledge tables (for example
    /// `dodge` or `minecraft`) and `game_id` differs from the currently active knowledge
    /// `game_id`, clears the previous game's stale knowledge tables and publishes an empty
    /// [`maelstrom_core::data_service::KnowledgeDomainState`] for `game_id`.
    fn sync_workspace_knowledge_transactional(
        &mut self,
        game_id: &str,
        ws_path: &Path,
        expected_dest_game_id: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        use maelstrom_core::adapter_manifest::AdapterManifest;
        use maelstrom_core::data_service::{DataTopic, KnowledgeDomainState};

        if !ws_path.is_dir() {
            return Err(format!(
                "workspace_dir does not exist or is not a directory: {}",
                ws_path.display()
            ));
        }

        if let Some(dest_id) = expected_dest_game_id {
            if dest_id != game_id {
                return Err(format!(
                    "destination adapter identity mismatch: selected workspace is '{dest_id}', requested '{game_id}'"
                ));
            }
        }

        let manifest_path = ws_path.join("manifest.json");
        let manifest_raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
            format!(
                "workspace_dir missing readable manifest.json '{}': {e}",
                manifest_path.display()
            )
        })?;
        let source_manifest = AdapterManifest::from_json(&manifest_raw).map_err(|e| {
            format!(
                "invalid source pack manifest '{}': {e:?}",
                manifest_path.display()
            )
        })?;
        if source_manifest.game_id != game_id {
            return Err(format!(
                "source pack identity mismatch: manifest declares game_id '{}', requested '{game_id}'",
                source_manifest.game_id
            ));
        }

        let mut staged = crate::data_server::MaelstromDataServer::new(game_id);
        staged.load_workspace_knowledge_dir(game_id, ws_path)?;
        let kn = staged.categorized.knowledge().clone();
        let staged_tables = [
            kn.world_topology_json.is_some(),
            kn.combat_knowledge_json.is_some(),
            kn.quest_anchors_json.is_some(),
            kn.activity_catalog_json.is_some(),
            kn.fishing_catalog_json.is_some(),
            kn.pet_and_chest_catalog_json.is_some(),
            kn.gardening_and_bazaar_catalog_json.is_some(),
        ]
        .iter()
        .filter(|loaded| **loaded)
        .count();

        if staged_tables == 0 {
            let prior = self.data_server.categorized.knowledge();
            let switching_games = prior.game_id != game_id;
            let prior_had_tables = prior.world_topology_json.is_some()
                || prior.combat_knowledge_json.is_some()
                || prior.quest_anchors_json.is_some()
                || prior.activity_catalog_json.is_some()
                || prior.fishing_catalog_json.is_some()
                || prior.pet_and_chest_catalog_json.is_some()
                || prior.gardening_and_bazaar_catalog_json.is_some();
            if switching_games {
                let empty = KnowledgeDomainState {
                    game_id: game_id.to_string(),
                    pack_version: 1,
                    ..Default::default()
                };
                let encoded = serde_json::to_string(&empty)
                    .map_err(|e| format!("serialize cleared knowledge: {e}"))?;
                let (rev, notified) = self
                    .data_server
                    .publish_domain_json_with_delivery(DataTopic::Knowledge as u32, &encoded)?;
                return Ok(serde_json::json!({
                    "ok": true,
                    "game_id": game_id,
                    "tables_loaded": 0,
                    "revision": rev,
                    "committed": true,
                    "cleared_prior_game_knowledge": prior_had_tables,
                    "preserved_prior_knowledge": false,
                    "subscribers_notified": notified,
                    "loaded_world_topology": false,
                    "loaded_combat_knowledge": false,
                    "loaded_quest_anchors": false,
                    "loaded_activity_catalog": false,
                    "loaded_fishing_catalog": false,
                    "loaded_pet_and_chest_catalog": false,
                    "loaded_gardening_and_bazaar_catalog": false,
                    "anchor_count": 0,
                }));
            }
            let prior_rev = prior.revision;
            return Ok(serde_json::json!({
                "ok": true,
                "game_id": game_id,
                "tables_loaded": 0,
                "revision": prior_rev,
                "committed": false,
                "cleared_prior_game_knowledge": false,
                "preserved_prior_knowledge": prior_rev > 0,
                "subscribers_notified": 0,
                "loaded_world_topology": false,
                "loaded_combat_knowledge": false,
                "loaded_quest_anchors": false,
                "loaded_activity_catalog": false,
                "loaded_fishing_catalog": false,
                "loaded_pet_and_chest_catalog": false,
                "loaded_gardening_and_bazaar_catalog": false,
                "anchor_count": 0,
            }));
        }

        let encoded =
            serde_json::to_string(&kn).map_err(|e| format!("serialize staged knowledge: {e}"))?;
        let (_, notified) = self
            .data_server
            .publish_domain_json_with_delivery(DataTopic::Knowledge as u32, &encoded)?;
        let mut summary = self.knowledge_summary_json();
        if let Some(obj) = summary.as_object_mut() {
            obj.insert(
                "subscribers_notified".to_string(),
                serde_json::json!(notified),
            );
        }
        Ok(summary)
    }

    fn knowledge_summary_json(&self) -> serde_json::Value {
        use maelstrom_core::data_service::{DataTopic, DataTopicMask};

        let kn = self.data_server.categorized.knowledge();
        let tables_loaded = [
            kn.world_topology_json.is_some(),
            kn.combat_knowledge_json.is_some(),
            kn.quest_anchors_json.is_some(),
            kn.activity_catalog_json.is_some(),
            kn.fishing_catalog_json.is_some(),
            kn.pet_and_chest_catalog_json.is_some(),
            kn.gardening_and_bazaar_catalog_json.is_some(),
        ]
        .iter()
        .filter(|loaded| **loaded)
        .count();
        serde_json::json!({
            "ok": true,
            "game_id": kn.game_id,
            // Absent table files are not an error for the loader, so callers that need knowledge
            // (qualify-pack) must check this count rather than `ok`.
            "tables_loaded": tables_loaded,
            "revision": kn.revision,
            "knowledge_subscribers": self
                .data_server
                .topic_subscriber_count(DataTopicMask::from_topic(DataTopic::Knowledge)),
            "loaded_world_topology": kn.world_topology_json.is_some(),
            "loaded_combat_knowledge": kn.combat_knowledge_json.is_some(),
            "loaded_quest_anchors": kn.quest_anchors_json.is_some(),
            "loaded_activity_catalog": kn.activity_catalog_json.is_some(),
            "loaded_fishing_catalog": kn.fishing_catalog_json.is_some(),
            "loaded_pet_and_chest_catalog": kn.pet_and_chest_catalog_json.is_some(),
            "loaded_gardening_and_bazaar_catalog": kn.gardening_and_bazaar_catalog_json.is_some(),
            "anchor_count": kn.anchor_count,
        })
    }

    /// Runs the full offline/live-observe qualification sequence for a game workspace (`slug`)
    /// through `RustJobDeckHost`'s canonical pipe commands, returning a JSON qualification receipt.
    ///
    /// Fails closed: `slug` must be a single path component (it is joined onto `games_dir` and
    /// names the output files); a knowledge step that loads no table is skipped, not passed; `live_observe`
    /// without `hwnd` records a failed capture step instead of silently skipping capture and
    /// sensors. Skipped steps are reported in `skipped_steps` and never counted as passed, so an
    /// offline receipt (`live_observe: false`) is not a live qualification.
    pub fn qualify_pack(
        &mut self,
        slug: &str,
        live_observe: bool,
        hwnd: Option<u64>,
        process_name: Option<&str>,
        out_dir: Option<&Path>,
        now_ms: u64,
    ) -> String {
        let Some(games_dir) = self.mcp.games_dir().map(|p| p.to_path_buf()) else {
            return serde_json::json!({ "ok": false, "error": "games_dir not bound" }).to_string();
        };
        let slug_is_component = !slug.is_empty()
            && slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            && !slug.starts_with('.');
        if !slug_is_component {
            return serde_json::json!({
                "ok": false,
                "error": format!("slug '{slug}' must be one path component ([A-Za-z0-9_.-], not starting with '.')")
            })
            .to_string();
        }
        let ws_dir = games_dir.join(slug);
        if !ws_dir.is_dir() {
            return serde_json::json!({
                "ok": false,
                "error": format!("workspace '{}' not found in {}", slug, games_dir.display())
            })
            .to_string();
        }

        let mpck_out = out_dir
            .unwrap_or(&self.data_root)
            .join(format!("{slug}.qualify.mpck"));
        let mut steps = Vec::<serde_json::Value>::new();
        let run_step = |host: &mut Self,
                        steps: &mut Vec<serde_json::Value>,
                        name: &str,
                        req: serde_json::Value|
         -> bool {
            let raw = host.handle_command(&req.to_string(), now_ms);
            let parsed: serde_json::Value = serde_json::from_str(&raw)
                .unwrap_or_else(|_| serde_json::json!({ "ok": false, "raw": raw }));
            let ok = parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            steps.push(serde_json::json!({
                "step": name,
                "ok": ok,
                "skipped": false,
                "detail": parsed,
            }));
            ok
        };

        run_step(
            self,
            &mut steps,
            "adapter-select",
            serde_json::json!({ "command": "adapter-select", "slug": slug }),
        );
        run_step(
            self,
            &mut steps,
            "data-load-workspace-knowledge",
            serde_json::json!({
                "command": "data-load-workspace-knowledge",
                "game_id": slug,
                "workspace_dir": ws_dir.to_string_lossy(),
            }),
        );
        if let Some(step) = steps.last_mut() {
            let tables = step["detail"]["tables_loaded"].as_u64().unwrap_or(0);
            // Not every pack ships knowledge tables (dodge and minecraft have none), so this is
            // reported as skipped rather than failed, and never counted as a pass.
            if step["ok"] == serde_json::json!(true) && tables == 0 {
                step["skipped"] = serde_json::json!(true);
                step["reason"] = serde_json::json!("workspace has no knowledge tables");
            }
        }
        let packed_ok = run_step(
            self,
            &mut steps,
            "mpck-pack-workspace",
            serde_json::json!({
                "command": "mpck-pack-workspace",
                "slug": slug,
                "output_path": mpck_out.to_string_lossy(),
            }),
        );
        if packed_ok {
            run_step(
                self,
                &mut steps,
                "mpck-inspect-routines",
                serde_json::json!({
                    "command": "mpck-inspect-routines",
                    "mpck_path": mpck_out.to_string_lossy(),
                }),
            );
        }
        run_step(
            self,
            &mut steps,
            "onboard-start",
            serde_json::json!({
                "command": "onboard-start",
                "slug": slug,
                "hwnd": hwnd,
                "process_name": process_name,
                "mode": "Observe",
                "profile": "dry_run",
            }),
        );
        if live_observe {
            let mut preflight_req = serde_json::json!({
                "command": "preflight-window",
                "slug": slug,
            });
            if let Some(h) = hwnd {
                preflight_req["hwnd"] = serde_json::json!(h);
            }
            run_step(self, &mut steps, "preflight-window", preflight_req);
            if let Some(h) = hwnd {
                run_step(
                    self,
                    &mut steps,
                    "capture-open",
                    serde_json::json!({ "command": "capture-open", "hwnd": h }),
                );
                run_step(
                    self,
                    &mut steps,
                    "capture-frame-meta",
                    serde_json::json!({
                        "command": "capture-frame-meta",
                        "wait_ms": crate::wgc_capture::DEFAULT_WGC_FIRST_FRAME_WAIT_MS,
                    }),
                );
                // Defense-in-depth: fail the qualification step unless a usable frame arrived
                // (Codex P-1 live run).
                if let Some(step) = steps.last_mut() {
                    fail_step_without_frame(step);
                }
                let hud_crop_out = out_dir
                    .unwrap_or(&self.data_root)
                    .join(format!("hud_crop_{slug}.bmp"));
                run_step(
                    self,
                    &mut steps,
                    "evaluate-sensors",
                    sensor_qualification_request(slug, &ws_dir, Some(&hud_crop_out)),
                );
                if let Some(step) = steps.last_mut() {
                    fail_step_on_missing_rois(step);
                }
                run_step(
                    self,
                    &mut steps,
                    "capture-close",
                    serde_json::json!({ "command": "capture-close" }),
                );
            } else {
                // Without a target window no frame can be captured or sensed; report that as a
                // failure so a live receipt never passes on preflight alone.
                steps.push(serde_json::json!({
                    "step": "capture-open",
                    "ok": false,
                    "skipped": false,
                    "detail": "live_observe requires hwnd; capture-frame-meta and evaluate-sensors did not run",
                }));
            }
        } else {
            steps.push(serde_json::json!({
                "step": "live-observe-preflight",
                "ok": true,
                "skipped": true,
                "detail": "offline dry-run (pass --live-observe on WinSta0\\Default with target window for preflight-window, capture-open, and evaluate-sensors)",
            }));
        }

        run_step(
            self,
            &mut steps,
            "onboard-stop",
            serde_json::json!({ "command": "onboard-stop" }),
        );
        run_step(
            self,
            &mut steps,
            "cleanup-verify",
            serde_json::json!({
                "command": "cleanup-verify",
                "check_os_keys": live_observe,
            }),
        );

        if out_dir.is_none() {
            let _ = std::fs::remove_file(&mpck_out);
        }

        let flag =
            |s: &serde_json::Value, k: &str| s.get(k).and_then(|v| v.as_bool()) == Some(true);
        let skipped_steps = steps.iter().filter(|s| flag(s, "skipped")).count();
        let passed_steps = steps
            .iter()
            .filter(|s| flag(s, "ok") && !flag(s, "skipped"))
            .count();
        let total_steps = steps.len();
        let all_ok = passed_steps + skipped_steps == total_steps;
        let receipt = serde_json::json!({
            "ok": all_ok,
            "slug": slug,
            "mode": "Observe",
            "live_observe": live_observe,
            "passed_steps": passed_steps,
            "skipped_steps": skipped_steps,
            "total_steps": total_steps,
            "next_live_command": format!(
                ".\\target\\release\\maelstrom-runner.exe --qualify-pack --slug {slug} --live-observe --hwnd <HWND>"
            ),
            "steps": steps,
        });
        let receipt_str = receipt.to_string();
        if let Some(dir) = out_dir {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(
                dir.join(format!("qualification_receipt_{slug}.json")),
                serde_json::to_string_pretty(&receipt).unwrap_or_else(|_| receipt_str.clone()),
            );
        }
        receipt_str
    }

    /// True when selecting `slug` would replace a different selected workspace.
    fn changes_workspace(&self, slug: &str) -> bool {
        self.selected_workspace
            .as_deref()
            .is_some_and(|prev| prev != slug)
    }

    /// Ends the old session and loads `slug`'s knowledge for an onboard that changes workspace.
    fn replace_onboard_workspace(&mut self, slug: &str) -> Result<(), String> {
        let manifest = self.mcp.read_workspace_manifest(slug)?;
        let ws_path = self
            .mcp
            .games_dir()
            .map(|dir| dir.join(slug))
            .ok_or_else(|| "games_dir not configured".to_string())?;
        self.end_session_for_workspace_switch()?;
        self.sync_workspace_knowledge_transactional(
            &manifest.game_id,
            &ws_path,
            Some(&manifest.game_id),
        )
        .map(|_| ())
    }

    /// Ends the current workspace's session before another workspace replaces it: releases the
    /// input lease, disconnects the window and drops the deck, resources and quest planners.
    /// Pause and stop latches are left as they are. Fails, so the caller keeps the old selection,
    /// when input cleanup cannot be confirmed; the session stays ended either way.
    fn end_session_for_workspace_switch(&mut self) -> Result<(), String> {
        self.emergency_release_live_inputs();
        let held = self.lease.take();
        let had_lease = held.is_some();
        let released = held.map_or(Ok(()), |lease| lease.release());
        self.switch_target(None);
        self.deck.clear();
        #[cfg(feature = "w101-builtin")]
        self.fetch_quest_sessions.clear();
        // Publish only what changes, so an idle switch consumes no data-service sequence.
        let resources = self.data_server.categorized.resources();
        let cleared = maelstrom_core::data_service::ResourcesDomainState {
            revision: resources.revision,
            ..Default::default()
        };
        if *resources != cleared {
            let encoded = serde_json::to_string(&cleared)
                .map_err(|e| format!("encode cleared resources: {e}"))?;
            self.data_server
                .publish_domain_json_with_delivery(
                    maelstrom_core::data_service::DataTopic::Resources as u32,
                    &encoded,
                )
                .map_err(|e| format!("clear resources: {e}"))?;
        }
        if had_lease {
            self.publish_host_governance("WorkspaceSwitch");
        }
        released.map_err(|e| format!("workspace switch refused: lease release failed: {e}"))?;
        if self.recovery_notice_exists() {
            return Err("workspace switch refused: input recovery required".to_string());
        }
        Ok(())
    }

    fn switch_target(&mut self, hwnd: Option<u64>) {
        if hwnd.is_some() && self.connected_hwnd == hwnd {
            return;
        }
        let obs_target_mismatch = self
            .data_server
            .categorized
            .context()
            .observation_identity
            .as_ref()
            .is_some_and(|id| id.target_hwnd != hwnd)
            || self
                .bridge_context_observation
                .as_ref()
                .is_some_and(|obs| obs.identity.target_hwnd != hwnd);
        if self.connected_hwnd.is_some() || hwnd.is_none() {
            self.emergency_release_live_inputs();
            self.lease = None;
        }
        if self.connected_hwnd.is_some() || hwnd.is_none() || obs_target_mismatch {
            self.bridge_context_observation = None;
        }
        if (self.connected_hwnd.is_some() || hwnd.is_none() || obs_target_mismatch)
            && self
                .data_server
                .categorized
                .context()
                .observation_identity
                .is_some()
        {
            // Clear resident context on disconnect or target switch so facts from a previous
            // window cannot leak into `snapshot` projections or downstream topic mirrors.
            if let Ok(encoded) =
                serde_json::to_string(&maelstrom_core::data_service::ContextDomainState::default())
            {
                let _ = self.data_server.publish_domain_json_with_delivery(
                    maelstrom_core::data_service::DataTopic::Context as u32,
                    &encoded,
                );
            }
        }
        #[cfg(windows)]
        {
            self.wgc_capturer = None;
            self.audio_pump = None;
        }
        self.audio_loopback_pid = None;
        self.audio_ring = std::sync::Arc::new(std::sync::Mutex::new(
            crate::wasapi_loopback::ProcessAudioRing::new(16_000, 4096),
        ));
        self.preflight_owner = self.preflight_owner.filter(|(h, _)| Some(*h) == hwnd);
        self.active_onboard = None;
        self.diff_lineage.clear_observations();
        self.target_tracker = Default::default();
        self.vitals_recorded_host_ms = None;
        self.aer_tracker = Default::default();
        self.foveated_sensors = Default::default();
        self.connected_hwnd = hwnd;
        let ws = self.selected_workspace.as_deref().unwrap_or("unselected");
        let tid = hwnd.map_or_else(|| String::from("disconnected"), |h| format!("hwnd:{h}"));
        let clean = self.live_actuator.is_clean() && !self.recovery_notice_exists();
        let _ = self.executive.sync_target_and_authority(
            ws,
            &tid,
            0,
            self.lease.is_some(),
            self.preflight_owner.is_some(),
            clean,
            self.ll_latched(),
        );
    }

    /// Builds the `schemaVersion: 1` bridge `result` object for `"snapshot"` commands.
    ///
    /// Fail-closed invariants:
    /// - Replayed contexts (`replay_namespace.is_some()`), absent providers
    ///   (`!provider_present`), missing/invalid timestamps (`captured_ms == 0`), unattributed
    ///   observations (neither `target_hwnd` nor `target_pid`), and foreign-window observations
    ///   (`connected_hwnd` set and `id.target_hwnd != connected_hwnd`) never emit `facts` or
    ///   `aliases`.
    /// - Only genuinely observed, typed, finite/sanitized fields (`zone.name`, `combat.active`,
    ///   `position.x/y/z`) are emitted as `"fresh"` aliases; boot defaults (`zone = "Unknown"`,
    ///   `in_combat = false`) and uncalibrated vitals ratios are never fabricated into aliases.
    fn build_bridge_snapshot_result(&self) -> serde_json::Value {
        let ctx = self.data_server.categorized.context();
        let live = (|| {
            // A replayed or cleared resident context withdraws the projection.
            if ctx.replay_namespace.is_some() {
                return None;
            }
            let ctx_id = ctx.observation_identity.as_ref()?;
            let obs = self.bridge_context_observation.as_ref()?;
            let id = &obs.identity;
            // Never project a previous target's cached bridge facts after the resident context
            // moved to a different target (e.g. a vitals-only or sensor patch for Target B).
            if (
                ctx_id.game_id.as_str(),
                ctx_id.target_pid,
                ctx_id.target_hwnd,
            ) != (id.game_id.as_str(), id.target_pid, id.target_hwnd)
            {
                return None;
            }
            if let Some(clock) = &self.host_wall_ms {
                clock()
                    .checked_sub(id.captured_ms)
                    .filter(|age| *age <= BRIDGE_FRESHNESS_MS)?;
            }
            if !id.provider_present {
                return None;
            }
            let game_id = id.game_id.trim();
            let provider_id = id.provider_id.trim();
            if game_id.is_empty() || provider_id.is_empty() {
                return None;
            }
            let observed_utc = format_epoch_ms_rfc3339_utc(id.captured_ms)?;
            if let Some(conn_hwnd) = self.connected_hwnd {
                if id.target_hwnd != Some(conn_hwnd) {
                    return None;
                }
            }
            let target_id = match (id.target_hwnd, id.target_pid) {
                (Some(hwnd), Some(pid)) => format!("hwnd:{hwnd}:pid:{pid}"),
                (Some(hwnd), None) => format!("hwnd:{hwnd}"),
                (None, Some(pid)) => format!("pid:{pid}"),
                (None, None) => return None,
            };
            Some((obs, game_id, provider_id, target_id, observed_utc))
        })();

        let connected = self.connected_hwnd.is_some() || live.is_some();
        let mut aliases: Vec<serde_json::Value> = Vec::new();
        let mut emitted: std::collections::BTreeSet<&'static str> =
            std::collections::BTreeSet::new();

        let facts = if let Some((obs, game_id, provider_id, target_id, observed_utc)) = live {
            let mut push_alias =
                |alias_id: &'static str, data_type: &'static str, value: serde_json::Value| {
                    emitted.insert(alias_id);
                    aliases.push(serde_json::json!({
                        "id": alias_id,
                        "quality": "fresh",
                        "targetId": target_id,
                        "observedUtc": observed_utc,
                        "source": provider_id,
                        "gameId": game_id,
                        "dataType": data_type,
                        "value": value,
                    }));
                };

            if let Some(raw_zone) = obs.zone.as_deref() {
                let zone = raw_zone.trim();
                if !zone.is_empty()
                    && !zone.eq_ignore_ascii_case("unknown")
                    && zone.chars().count() <= 128
                    && !zone.chars().any(char::is_control)
                {
                    push_alias("zone.name", "STRING", serde_json::json!(zone));
                }
            }
            if let Some(in_combat) = obs.in_combat {
                push_alias("combat.active", "BOOL", serde_json::json!(in_combat));
            }
            if let Some([x, y, z]) = obs.position {
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    push_alias("position.x", "REAL", serde_json::json!(x));
                    push_alias("position.y", "REAL", serde_json::json!(y));
                    push_alias("position.z", "REAL", serde_json::json!(z));
                }
            }

            serde_json::json!({
                "targetId": target_id,
                "source": provider_id,
                "observedUtc": observed_utc,
                "gameId": game_id,
                "observationId": obs.identity.observation_id,
            })
        } else {
            serde_json::Value::Null
        };

        let unavailable: Vec<&'static str> = BRIDGE_FACT_IDS
            .iter()
            .copied()
            .filter(|id| !emitted.contains(id))
            .collect();

        serde_json::json!({
            "connected": connected,
            "facts": facts,
            "aliases": aliases,
            "unavailable": unavailable,
            "freshnessSeconds": BRIDGE_FRESHNESS_MS / 1_000,
            "note": "Absent readings are unknown. No vitals or context facts are inferred from defaults.",
        })
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Installs the global keyboard/mouse hooks feeding this host's own latches, which its
    /// dispatch paths check.
    #[cfg(windows)]
    pub fn attach_ll_hooks(&self) -> Result<crate::ll_input_hooks::LlHookThreadGuard, String> {
        crate::ll_input_hooks::LlHookThreadGuard::start_shared(self.ll_hook_state())
    }

    /// True while physical Escape or user takeover forbids dispatch.
    fn ll_latched(&self) -> bool {
        use std::sync::atomic::Ordering;
        self.ll_hook_state.hard_stop.load(Ordering::Acquire)
            || self.ll_hook_state.human_takeover.load(Ordering::Acquire)
    }

    /// NORMAL-mode guarded resume before live input (`AGENTS.md`, runtime boundaries). Human input
    /// or focus loss pauses dispatch; it resumes once `hwnd` is in front and there has been no
    /// human input for [`RESUME_QUIET_MS`], all within the request's `wait_for_focus_ms` budget
    /// (default 60 s, at most 5 min). The owner breaks focus to relay messages during live runs
    /// (2026-12-09), so a latch that never clears made every run die on the first glance away.
    ///
    /// Never resumes: the Escape hard stop, an explicit host pause or stop, a request with
    /// `"resume": "safe"`, or a host without an injected clock. Returns `Ok(true)` if it waited
    /// and resumed, `Ok(false)` if nothing was latched. Callers re-verify target identity and the
    /// latches afterwards (`live_dispatch_refusal`), so a resume never skips those checks.
    fn guarded_resume(&self, hwnd: u64, parsed: &serde_json::Value) -> Result<bool, String> {
        use std::sync::atomic::Ordering;
        const REFUSED: &str = "ll-hook-takeover-or-hard-stop";
        let st = &self.ll_hook_state;
        if st.hard_stop.load(Ordering::Acquire) || self.stopped || self.paused {
            return Err(REFUSED.into());
        }
        if !st.human_takeover.load(Ordering::Acquire) {
            return Ok(false);
        }
        let safe = parsed.get("resume").and_then(|v| v.as_str()) == Some("safe");
        let Some(clock) = self.host_clock_ms.as_ref().filter(|_| !safe) else {
            return Err(REFUSED.into());
        };
        let budget = parsed
            .get("wait_for_focus_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(60_000)
            .min(300_000);
        let start = clock();
        let mut quiet_from = start;
        eprintln!(
            "deck_pipe_server: paused for human input or focus loss; resuming after {RESUME_QUIET_MS} ms quiet with the target in front (budget {budget} ms)"
        );
        loop {
            let now = clock();
            let elapsed = now.saturating_sub(start);
            if elapsed >= budget {
                return Err(format!(
                    "{REFUSED}: no {RESUME_QUIET_MS} ms quiet within {budget} ms"
                ));
            }
            // Input since the last look restarts the quiet period.
            if st.human_takeover.swap(false, Ordering::AcqRel) {
                st.mouse_activity.store(false, Ordering::Release);
                st.explicit_takeover.store(false, Ordering::Release);
                quiet_from = now;
            }
            // Wait (bounded) until the target is in front; a wait means focus was away, which
            // also restarts the quiet period.
            self.live_actuator
                .wait_for_foreground_and_countdown(hwnd, budget - elapsed, 100, clock, || {
                    self.stopped || self.paused || st.hard_stop.load(Ordering::Acquire)
                })
                .map_err(|e| format!("{REFUSED}: {e:?}"))?;
            let after = clock();
            if after.saturating_sub(now) > 400 {
                quiet_from = after;
            }
            if !st.human_takeover.load(Ordering::Acquire)
                && after.saturating_sub(quiet_from) >= RESUME_QUIET_MS
            {
                eprintln!("deck_pipe_server: resumed after {} ms", after - start);
                return Ok(true);
            }
        }
    }

    /// Why live input may not go to `hwnd` under `manifest`: the window's process must satisfy the
    /// manifest's build pin at dispatch time, and the latches are read again after that check.
    fn live_dispatch_refusal(
        &self,
        hwnd: u64,
        manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
    ) -> Option<String> {
        let rule = crate::client_probe::TargetIdentityRule {
            expected_build_fingerprint: manifest.game_build_fingerprint.clone().unwrap_or_default(),
            expected_image_sha256: None,
        };
        let probe = crate::client_probe::WindowsClientProcessProbe;
        if let Err(err) = crate::client_probe::verify_target_identity(&probe, hwnd, manifest, &rule)
        {
            return Some(format!("target-identity: {err}"));
        }
        self.ll_latched()
            .then(|| "ll-hook-takeover-or-hard-stop".to_string())
    }

    pub fn ll_hook_state(&self) -> std::sync::Arc<crate::ll_input_hooks::LlHookSharedState> {
        std::sync::Arc::clone(&self.ll_hook_state)
    }

    /// Executes one host-native closed-loop graded trial (`PROP-HOST-CALIBRATION-RUNNER-01`, `P-48`):
    /// `Before Fresh Frame -> Optional Drop-Ahead Gate -> Calibrate/Play Dispatch -> Settle ->
    /// After Fresh Frame -> Visual Grader -> Cleanup Verify -> CalibrationTally & Teach Receipt`.
    fn handle_run_card_trial(&mut self, parsed: &serde_json::Value, now_ms: u64) -> String {
        use crate::calibration_runner::{
            grade_visual_trial, VisualTrialGraderKind, DEFAULT_STALL_AFTER_FAILURES,
        };
        use maelstrom_core::mimicry::BindingStatus;
        use maelstrom_core::onboard_packet::OnboardPermissionMode;

        if self.stopped || self.paused || self.lease.is_none() {
            return serde_json::json!({ "ok": false, "error": "host-not-leased-or-paused" })
                .to_string();
        }
        // Live trials take the NORMAL guarded resume before any frame is taken; dry runs send
        // nothing and refuse on any latch as before.
        let live_req = !parsed
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let gate_hwnd = parsed
            .get("hwnd")
            .and_then(|v| v.as_u64())
            .or(self.connected_hwnd)
            .unwrap_or(0);
        let latch_err = if live_req {
            self.guarded_resume(gate_hwnd, parsed).err()
        } else {
            self.ll_latched()
                .then(|| "ll-hook-takeover-or-hard-stop".to_string())
        };
        if let Some(e) = latch_err {
            return serde_json::json!({ "ok": false, "error": e }).to_string();
        }
        let mode_raw = parsed
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("Calibrate");
        let mode = match OnboardPermissionMode::parse_str(mode_raw) {
            Ok(m) if m.actuates() => m,
            Ok(_) => {
                return serde_json::json!({
                    "ok": false,
                    "error": "Observe mode cannot execute actuating run-card trials"
                })
                .to_string()
            }
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };

        let dry_run = parsed
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let hwnd = parsed
            .get("hwnd")
            .and_then(|v| v.as_u64())
            .or(self.connected_hwnd)
            .unwrap_or(0);
        let slug = parsed
            .get("slug")
            .and_then(|v| v.as_str())
            .or(self.selected_workspace.as_deref())
            .unwrap_or("");

        if !dry_run && parsed.get("manifest_json").is_some() {
            return serde_json::json!({
                "ok": false,
                "error": "manifest_json is dry-run only; live run-card uses workspace manifest"
            })
            .to_string();
        }
        let manifest_raw_opt = parsed
            .get("manifest_json")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                self.mcp.games_dir().and_then(|gdir| {
                    std::fs::read_to_string(gdir.join(slug).join("manifest.json")).ok()
                })
            });
        let manifest = if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
            match maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw) {
                Ok(m) => m,
                Err(e) => {
                    return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                        .to_string()
                }
            }
        } else {
            match self.mcp.read_workspace_manifest(slug) {
                Ok(m) => m,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            }
        };

        let grader_str = parsed
            .get("grader")
            .and_then(|v| v.as_str())
            .unwrap_or("any_frame_change");
        let grader = match VisualTrialGraderKind::parse_str(grader_str) {
            Ok(g) => g,
            Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
        };

        let trial_id = parsed
            .get("trial_id")
            .and_then(|v| v.as_str())
            .unwrap_or("host_trial");
        let hold_ms = parsed
            .get("hold_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            // 4 s: a measured walk long enough to show base speed (the burst holds 4 s at
            // 60 fps). The drop-ahead check runs before the press only, so long holds belong in
            // flat test worlds; 2 s was the earlier pulse bound.
            .min(4_000);
        let settle_ms = parsed
            .get("settle_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(200)
            .min(3_000);
        let stall_after = parsed
            .get("stall_after")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::from(DEFAULT_STALL_AFTER_FAILURES)) as u32;
        let require_drop_ahead = parsed
            .get("require_drop_ahead_safe")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if !dry_run {
            if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                return serde_json::json!({ "ok": false, "error": err }).to_string();
            }
        }

        // Monitoring: with `evidence_dir`, the trial's before/after frames and its verdict and
        // receipt are kept in `<evidence_dir>/<trial_id>/`.
        let evidence_dir = parsed
            .get("evidence_dir")
            .and_then(|v| v.as_str())
            .map(|d| std::path::PathBuf::from(d).join(trial_id));
        // Visible pre-dispatch countdown for live trials (AGENTS.md runtime boundaries), the same
        // sustained-quiet countdown `actuate-manifest-action` runs. It comes before the `Before`
        // frame so the graded pair is not stale; a longer `countdown_ms` and `settle_ms` is the
        // slow-motion setting. Human input, focus loss, pause or stop during it ends the trial
        // with nothing sent.
        if !dry_run {
            let countdown_ms = parsed
                .get("countdown_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(
                    crate::safe_input_actuator::SafeActuatorConfig::DEFAULT_PRE_DISPATCH_COUNTDOWN_MS,
                )
                .min(30_000);
            if countdown_ms > 0 {
                if let Some(ref clock) = self.host_clock_ms {
                    if let Err(err) = self.live_actuator.wait_for_foreground_and_countdown(
                        hwnd,
                        0,
                        countdown_ms,
                        clock,
                        || self.stopped || self.paused || self.ll_latched(),
                    ) {
                        return serde_json::json!({
                            "ok": false,
                            "sent": false,
                            "error": format!("{err:?}")
                        })
                        .to_string();
                    }
                }
            }
        }

        // 1. Capture `Before` frame (inline BGRA in dry-run/test, or fresh WGC frame live).
        let inline_w = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let inline_h = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let (before_bgra, width, height): (Vec<u8>, u32, u32) =
            if let Some(arr) = parsed.get("before_bgra").and_then(|v| v.as_array()) {
                (
                    arr.iter()
                        .filter_map(|n| n.as_u64().map(|b| b as u8))
                        .collect(),
                    inline_w,
                    inline_h,
                )
            } else {
                #[cfg(windows)]
                {
                    let Some(ref cap) = self.wgc_capturer else {
                        return serde_json::json!({ "ok": false, "error": "wgc-capturer-not-open" })
                        .to_string();
                    };
                    match cap.grab_fresh_frame_with_timeout(2_000) {
                    Ok((Some(fr), _)) => (fr.bgra, fr.width, fr.height),
                    Ok((None, _)) => {
                        return serde_json::json!({ "ok": false, "error": "no-fresh-before-frame" })
                            .to_string()
                    }
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
                }
                #[cfg(not(windows))]
                {
                    return serde_json::json!({ "ok": false, "error": "missing-before_bgra" })
                        .to_string();
                }
            };

        if require_drop_ahead {
            match maelstrom_reflex::flow_kinematics::evaluate_drop_ahead_cliff_bgra(
                &before_bgra,
                width,
                height,
            ) {
                Ok(rep) if !rep.safe_to_step => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("drop-ahead-veto:{}", rep.reason),
                        "lava_or_fire_fraction": rep.lava_or_fire_fraction,
                        "void_dark_fraction": rep.void_dark_fraction,
                    })
                    .to_string();
                }
                Err(err) => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("drop-ahead-error:{err}")
                    })
                    .to_string();
                }
                Ok(_) => {}
            }
        }

        // Precondition for a position-graded trial: the coordinates must be readable on the
        // before frame, checked before anything is sent. Without it a trial run while a screen
        // covered the HUD (the creative inventory reopened between runs on 2026-12-09) sent the
        // key, failed and reset a Verified binding's streak for a reason that was not the
        // binding's. Refused here: nothing sent, nothing counted.
        let position_font = if grader.is_position_graded() {
            // A dry run with an inline manifest has no slug; its game_id names the pack.
            let pack = if slug.is_empty() {
                manifest.game_id.as_str()
            } else {
                slug
            };
            match self.live_position_font(pack) {
                Ok(f) => Some(f),
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            }
        } else {
            None
        };
        let before_reads = position_font
            .as_ref()
            .map(|font| crate::position_hud::read_position_both(&before_bgra, width, height, font));
        let before_xyz = before_reads.as_ref().and_then(|r| r.checked());
        let burst_row = before_reads.as_ref().and_then(|r| r.row_bounds);

        // Frame burst (live only, on by default): every frame presented during the hold and
        // the settle, offered by the polling loops below (`crate::trial_burst`). Grading a
        // trial on two stills sampled the game at under 1 fps and missed most of a jump.
        let burst_on = !dry_run
            && parsed
                .get("burst")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
        let burst_band =
            burst_row.and_then(|row| crate::trial_burst::HudBand::around_row(row, width, height));
        let recorder = burst_on.then(|| {
            crate::trial_burst::BurstRecorder::new(
                crate::trial_burst::BURST_MAX_FRAMES,
                crate::trial_burst::BURST_THUMB_MAX_W,
                burst_band,
            )
        });
        if position_font.is_some() && before_xyz.is_none() {
            return serde_json::json!({
                "ok": false,
                "sent": false,
                "counted_for_calibration": false,
                "error": "precondition: position unreadable on the before frame (a screen over the HUD?)",
            })
            .to_string();
        }

        // Offers the newest WGC frame to the burst recorder; called from the hold and settle
        // loops' clocks (every <= 10 ms). Copies only (thumbnail and HUD band); the HUD is read
        // after the trial. Does nothing without a recorder or an open capturer.
        let burst_poll = || {
            #[cfg(windows)]
            if let (Some(rec), Some(cap)) = (recorder.as_ref(), self.wgc_capturer.as_ref()) {
                if rec.wants_more() {
                    if let Ok(Some(fr)) = cap.try_grab_shared_frame() {
                        rec.offer(
                            &fr.bgra,
                            fr.width,
                            fr.height,
                            fr.frame_seq,
                            fr.frame_timestamp_ms,
                        );
                    }
                }
            }
        };
        // The burst starts at the press: frames buffered during the countdown are dropped.
        #[cfg(windows)]
        if let (Some(_), Some(cap)) = (recorder.as_ref(), self.wgc_capturer.as_ref()) {
            let _ = cap.drain_pool();
        }

        // 2. Dispatch bounded action through the host's lease-guarded actuator.
        let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
            self.lease_generation.max(1),
            "rust-job-deck-host",
            now_ms,
            5_000,
        );
        // Look steps sent during the hold (`look_during_hold`), reported with the trial.
        let mut looks_sent = 0u32;
        // What an `aim` look turned toward, reported with the trial.
        let mut aimed_at: Option<crate::entity_sight::EntityBlob> = None;
        let (binding_key, initial_status): (String, BindingStatus) = if let Some(action_id) = parsed
            .get("action_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            let Some(b) = manifest.calibration_binding(action_id) else {
                return serde_json::json!({
                    "ok": false,
                    "error": format!("missing-binding:{action_id}")
                })
                .to_string();
            };
            if !mode.may_dispatch(b.status) {
                return serde_json::json!({
                    "ok": false,
                    "error": format!("binding '{action_id}' ({:?}) not permitted in {:?}", b.status, mode)
                })
                .to_string();
            }
            // A skeleton-slot Candidate is dispatched from a copy that holds it as a binding;
            // the workspace manifest is not changed (promotion stays the ledger's job).
            let mut trial_manifest = manifest.clone();
            trial_manifest
                .requires_functions
                .entry(action_id.to_string())
                .or_insert_with(|| b.clone());
            // Optional camera turn while the key is held (walking while turning, strafing
            // around a point): a `shape`, eased `total_dx`/`total_dy`, or a constant rate.
            let hold_look = parsed
                .get("look_during_hold")
                .map(|l| look_schedule_from_json(l, hold_ms));
            // Optional chord: `with_held` actions held for the whole hold (Sprint), `taps`
            // pressed at `at_ms` for `hold_ms` (Jump mid-walk). Each is resolved like the main
            // action and gated again by the actuator.
            let mut chord = Vec::new();
            let with_held = parsed.get("with_held").and_then(|v| v.as_array());
            for id in with_held.into_iter().flatten().filter_map(|v| v.as_str()) {
                chord.push(crate::safe_input_actuator::ChordPart {
                    action_id: id.to_string(),
                    at_ms: 0,
                    hold_ms: None,
                });
            }
            let taps = parsed.get("taps").and_then(|v| v.as_array());
            for t in taps.into_iter().flatten() {
                let Some(id) = t.get("action_id").and_then(|v| v.as_str()) else {
                    return serde_json::json!({ "ok": false, "sent": false, "error": "a tap needs action_id" }).to_string();
                };
                chord.push(crate::safe_input_actuator::ChordPart {
                    action_id: id.to_string(),
                    at_ms: t
                        .get("at_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        .min(hold_ms),
                    hold_ms: Some(
                        t.get("hold_ms")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(80)
                            .clamp(10, 1_000),
                    ),
                });
            }
            for part in &chord {
                let Some(pb) = manifest.calibration_binding(&part.action_id) else {
                    return serde_json::json!({ "ok": false, "sent": false, "error": format!("missing-binding:{}", part.action_id) }).to_string();
                };
                trial_manifest
                    .requires_functions
                    .entry(part.action_id.clone())
                    .or_insert_with(|| pb.clone());
            }
            let combined = hold_look.is_some() || !chord.is_empty();
            let dispatch_res: Result<(u64, u32), crate::PlatformError> = if dry_run {
                let mock =
                    std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
                mock.set_foreground(Some(hwnd.max(1)));
                let act = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
                    mock,
                    crate::safe_input_actuator::SafeActuatorConfig {
                        min_sleep_clamp_ms: 0,
                        ..Default::default()
                    },
                );
                let t = std::sync::atomic::AtomicU64::new(now_ms);
                let tick = || t.fetch_add(10, std::sync::atomic::Ordering::Relaxed);
                if combined {
                    act.dispatch_manifest_action_for_mode_with_hold_and_look(
                        &trial_manifest,
                        action_id,
                        mode,
                        hwnd.max(1),
                        &lease_tok,
                        now_ms,
                        hold_ms,
                        hold_look.as_ref(),
                        &chord,
                        tick,
                        || false,
                    )
                } else {
                    act.dispatch_manifest_action_for_mode_with_hold(
                        &trial_manifest,
                        action_id,
                        mode,
                        hwnd.max(1),
                        &lease_tok,
                        now_ms,
                        hold_ms,
                        tick,
                        || false,
                    )
                    .map(|h| (h, 0))
                }
            } else if let Some(ref clock) = self.host_clock_ms {
                let tick = || {
                    burst_poll();
                    clock()
                };
                let abort = || self.stopped || self.paused || self.ll_latched();
                if combined {
                    self.live_actuator
                        .dispatch_manifest_action_for_mode_with_hold_and_look(
                            &trial_manifest,
                            action_id,
                            mode,
                            hwnd,
                            &lease_tok,
                            now_ms,
                            hold_ms,
                            hold_look.as_ref(),
                            &chord,
                            tick,
                            abort,
                        )
                } else {
                    self.live_actuator
                        .dispatch_manifest_action_for_mode_with_hold(
                            &trial_manifest,
                            action_id,
                            mode,
                            hwnd,
                            &lease_tok,
                            now_ms,
                            hold_ms,
                            tick,
                            abort,
                        )
                        .map(|h| (h, 0))
                }
            } else {
                self.live_actuator
                    .dispatch_verified_manifest_action(
                        &trial_manifest,
                        action_id,
                        hwnd,
                        &lease_tok,
                        now_ms,
                    )
                    .map(|()| (0, 0))
            };
            match dispatch_res {
                Ok((_, n)) => looks_sent = n,
                Err(err) => {
                    return serde_json::json!({ "ok": false, "error": format!("{err:?}") })
                        .to_string()
                }
            }
            (action_id.to_string(), b.status)
        } else if let Some(rel) = parsed.get("relative_look") {
            // `aim`: find what is in view on the before frame (`entity_sight`, superflat
            // background) and turn to put it on the crosshair: "largest" (usually nearest) or
            // "nearest" (closest to the crosshair). Nothing in view: nothing is sent.
            let mut rel = rel.clone();
            if let Some(how) = rel.get("aim").and_then(|v| v.as_str()) {
                use crate::entity_sight as es;
                let blobs = es::entity_blobs_bgra(
                    &before_bgra,
                    width,
                    height,
                    es::BackgroundModel::Superflat,
                );
                let (chx, chy) = es::crosshair(width, height, es::DEFAULT_TITLE_PX);
                let target = match how {
                    "nearest" => blobs.iter().min_by(|a, b| {
                        let d = |e: &es::EntityBlob| (e.cx - chx).hypot(e.cy - chy);
                        d(a).total_cmp(&d(b))
                    }),
                    _ => blobs.first(),
                };
                let Some(t) = target.copied() else {
                    return serde_json::json!({
                        "ok": false,
                        "sent": false,
                        "counted_for_calibration": false,
                        "error": "aim: nothing in view to aim at",
                    })
                    .to_string();
                };
                let (adx, ady) = es::counts_to_center(
                    t.cx,
                    t.cy,
                    width,
                    height,
                    es::DEFAULT_TITLE_PX,
                    rel.get("focal_px")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(es::DEFAULT_FOCAL_PX_AT_2560),
                    rel.get("deg_per_count")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(es::DEFAULT_DEG_PER_COUNT),
                );
                rel["dx"] = adx.into();
                rel["dy"] = ady.into();
                if rel.get("duration_ms").is_none() {
                    rel["duration_ms"] = 500.into();
                }
                aimed_at = Some(t);
            }
            let rel = &rel;
            let dx = rel.get("dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let dy = rel.get("dy").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            // A zero look moves nothing, so a trial of it measures nothing; counted, it failed
            // TurnCamera three times when used as a pause between live jumps (2026-12-09).
            // Pauses belong in `countdown_ms`.
            let shape = match rel.get("shape").and_then(|v| v.as_str()) {
                Some("circle") => Some(crate::safe_input_actuator::LookShape::Circle),
                Some("figure8") => Some(crate::safe_input_actuator::LookShape::FigureEight),
                Some(other) => {
                    return serde_json::json!({ "ok": false, "sent": false, "error": format!("unknown look shape {other:?}; use circle or figure8") }).to_string();
                }
                None => None,
            };
            if dx == 0 && dy == 0 && shape.is_none() {
                return serde_json::json!({
                    "ok": false,
                    "sent": false,
                    "counted_for_calibration": false,
                    "error": "relative_look with dx=0 and dy=0 measures nothing; use countdown_ms to wait",
                })
                .to_string();
            }
            let max_step = rel
                .get("max_step_px")
                .and_then(|v| v.as_i64())
                .unwrap_or(200)
                .clamp(1, 400) as i32;
            let guard = crate::safe_input_actuator::CursorLockGuard {
                pointer_locked: true,
                foreground_verified: true,
                max_step_px: max_step,
            };
            // `duration_ms` turns smoothly (eased in and out, `look_schedule_from_json`); without
            // it the whole delta goes out at once, which snaps the view.
            // `shape` ("circle" | "figure8") traces a closed path of `radius` counts.
            let eased = if let Some(shape) = shape {
                let dur = rel
                    .get("duration_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2_000)
                    .min(4_000);
                Some(crate::safe_input_actuator::LookSchedule::shape(
                    shape,
                    rel.get("radius")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(200.0)
                        .clamp(1.0, 2_000.0),
                    dur,
                    rel.get("ramp_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(dur / 4),
                    8,
                    max_step,
                ))
            } else {
                rel.get("duration_ms").and_then(|v| v.as_u64()).map(|d| {
                    let mut spec = rel.clone();
                    spec["total_dx"] = dx.into();
                    spec["total_dy"] = dy.into();
                    look_schedule_from_json(&spec, d)
                })
            };
            if !dry_run {
                let res = match (eased.as_ref(), self.host_clock_ms.as_ref()) {
                    (Some(look), Some(clock)) => self
                        .live_actuator
                        .dispatch_look_schedule(
                            hwnd,
                            look,
                            &lease_tok,
                            now_ms,
                            || {
                                burst_poll();
                                clock()
                            },
                            || self.stopped || self.paused || self.ll_latched(),
                        )
                        .map(|(_, n)| looks_sent = n),
                    _ => self
                        .live_actuator
                        .dispatch_guarded_relative_look(hwnd, dx, dy, &guard, &lease_tok, now_ms)
                        .map(|_| looks_sent = 1),
                };
                if let Err(err) = res {
                    return serde_json::json!({ "ok": false, "error": format!("{err:?}") })
                        .to_string();
                }
            } else if let Some(look) = eased.as_ref() {
                looks_sent = look.steps.len() as u32;
            }
            (String::from("TurnCamera"), BindingStatus::Candidate)
        } else if let Some(label) = parsed
            .get("click_label")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            match crate::calibration_runner::resolve_menu_label_frame_center(
                &before_bgra,
                width,
                height,
                label,
            ) {
                Ok([cx, cy]) => {
                    if !dry_run {
                        let evs = [
                            maelstrom_core::InputEvent::MouseMove {
                                x: cx as i32,
                                y: cy as i32,
                            },
                            maelstrom_core::InputEvent::MouseDown { button: 0 },
                            maelstrom_core::InputEvent::MouseUp { button: 0 },
                        ];
                        if let Err(err) = self
                            .live_actuator
                            .dispatch_batch_with_lease(hwnd, &evs, &lease_tok, now_ms)
                        {
                            return serde_json::json!({ "ok": false, "error": format!("{err:?}") })
                                .to_string();
                        }
                    }
                    (format!("MenuClick:{label}"), BindingStatus::Candidate)
                }
                Err(err) => return serde_json::json!({ "ok": false, "error": err }).to_string(),
            }
        } else {
            return serde_json::json!({
                "ok": false,
                "error": "run-card requires action_id, relative_look, or click_label"
            })
            .to_string();
        };

        // 3. Guarded human-pace settle window (continuously checking focus & takeover when live).
        if !dry_run && settle_ms > 0 {
            if let Some(ref clock) = self.host_clock_ms {
                if let Err(err) = self.live_actuator.wait_for_foreground_and_countdown(
                    hwnd,
                    0,
                    settle_ms,
                    || {
                        burst_poll();
                        clock()
                    },
                    || self.stopped || self.paused || self.ll_latched(),
                ) {
                    self.emergency_release_live_inputs();
                    return serde_json::json!({ "ok": false, "error": format!("{err:?}") })
                        .to_string();
                }
            }
        }

        let mut burst_frames = recorder.map(crate::trial_burst::BurstRecorder::into_frames);
        if let (Some(frames), Some(band), Some(row), Some(font)) = (
            burst_frames.as_mut(),
            burst_band,
            burst_row,
            position_font.as_ref(),
        ) {
            crate::trial_burst::read_band_positions(frames, band, row, font);
        }

        // 4. Capture `After` frame (inline BGRA in dry-run/test, or fresh WGC frame live).
        let after_bgra: Vec<u8> = if let Some(arr) =
            parsed.get("after_bgra").and_then(|v| v.as_array())
        {
            arr.iter()
                .filter_map(|n| n.as_u64().map(|b| b as u8))
                .collect()
        } else {
            #[cfg(windows)]
            {
                let Some(ref cap) = self.wgc_capturer else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "wgc-capturer-not-open"
                    })
                    .to_string();
                };
                match cap.grab_fresh_frame_with_timeout(2_000) {
                    Ok((Some(fr), _)) if fr.width == width && fr.height == height => fr.bgra,
                    Ok((Some(_), _)) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": "frame-dimension-changed-mid-trial"
                        })
                        .to_string()
                    }
                    Ok((None, _)) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": "no-fresh-after-frame"
                        })
                        .to_string()
                    }
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            #[cfg(not(windows))]
            {
                return serde_json::json!({ "ok": false, "error": "missing-after_bgra" })
                    .to_string();
            }
        };

        if let Some(dir) = evidence_dir.as_ref() {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(
                dir.join(format!("before_{width}x{height}.bgra")),
                &before_bgra,
            );
            let _ = std::fs::write(
                dir.join(format!("after_{width}x{height}.bgra")),
                &after_bgra,
            );
        }
        // 5. Grade visual effect + verify clean actuator release + record tally/promotion/stall.
        let cleanup_verified = self.live_actuator.is_clean() && !self.recovery_notice_exists();
        let burst_summary = burst_frames.as_deref().map(crate::trial_burst::summarize);
        let verdict = if let Some(font) = position_font.as_ref() {
            // The game's coordinates, cross-checked per frame (`PositionReads::checked`); the
            // before read was the precondition above. A rise is graded at its peak over the
            // burst (a jump is back down by the after frame); a move at the after frame, or
            // the burst's last read when the after frame is unreadable.
            let after_read =
                crate::position_hud::read_position_checked(&after_bgra, width, height, font);
            let burst_positions = burst_summary.as_ref().map(|s| s.positions.as_slice());
            let graded_after = match grader {
                VisualTrialGraderKind::PositionRose => burst_positions
                    .and_then(|p| p.iter().map(|(_, xyz)| *xyz).max_by_key(|xyz| xyz[1]))
                    .filter(|peak| after_read.is_none_or(|a| peak[1] > a[1]))
                    .or(after_read),
                _ => after_read.or_else(|| burst_positions.and_then(|p| p.last().map(|x| x.1))),
            };
            crate::calibration_runner::grade_position(
                grader,
                before_xyz,
                graded_after,
                hold_ms + settle_ms,
            )
        } else {
            match grade_visual_trial(grader, &before_bgra, &after_bgra, width, height) {
                Ok(v) => v,
                Err(err) => return serde_json::json!({ "ok": false, "error": err }).to_string(),
            }
        };

        // A dry run sent nothing, so it measured nothing: it is graded and reported but never
        // counted. Counting it let eleven dry trials on a paused frame build failure streaks,
        // and three dry passes on supplied frames would have promoted a binding to `Verified`
        // with no live input (AGENTS.md: promotion is for bindings *measured* working).
        if dry_run {
            let out = serde_json::json!({
                "ok": true,
                "dry_run": true,
                "verdict": verdict,
                "cleanup_verified": cleanup_verified,
                "counted_for_calibration": false,
                "receipt": null,
                "looks_sent": looks_sent,
                "aimed_at": aimed_at,
            });
            if let Some(dir) = evidence_dir.as_ref() {
                let _ = std::fs::write(dir.join("trial.json"), out.to_string());
            }
            return out.to_string();
        }
        // The input was sent but the grader could not measure its effect (periodic or blank
        // view, unread coordinates): reported with its evidence, never counted either way.
        if verdict.inconclusive {
            let out = serde_json::json!({
                "ok": true,
                "dry_run": false,
                "inconclusive": true,
                "verdict": verdict,
                "cleanup_verified": cleanup_verified,
                "counted_for_calibration": false,
                "receipt": null,
                "burst": burst_summary,
                "looks_sent": looks_sent,
                "aimed_at": aimed_at,
            });
            if let Some(dir) = evidence_dir.as_ref() {
                let _ = std::fs::write(dir.join("trial.json"), out.to_string());
            }
            return out.to_string();
        }
        match self.calibration_ledger.record_trial_outcome(
            &self.data_root,
            &manifest,
            manifest_raw_opt.as_deref(),
            trial_id,
            &binding_key,
            initial_status,
            mode,
            verdict.passed,
            cleanup_verified,
            &verdict.detail,
            verdict.primary_metric,
            stall_after,
            now_ms,
        ) {
            Ok(receipt) => {
                if receipt.promoted_to_verified {
                    self.cached_pack = None;
                }
                // Feed completed trial outcome online into the Quotiented Markov Troubleshooter (O(1)).
                let s_before = maelstrom_core::markov_troubleshooter::CanonicalStateKey::pack(
                    1,
                    1,
                    8,
                    false,
                    maelstrom_core::gamer_cognition::RealityMode::EmbodiedAvatar,
                    0,
                    1,
                );
                let s_after = maelstrom_core::markov_troubleshooter::CanonicalStateKey::pack(
                    1,
                    1,
                    8,
                    !receipt.passed,
                    maelstrom_core::gamer_cognition::RealityMode::EmbodiedAvatar,
                    0,
                    if receipt.passed { 2 } else { 1 },
                );
                let aff_hash = (binding_key.bytes().fold(17u16, |acc, b| {
                    acc.wrapping_mul(31).wrapping_add(u16::from(b))
                }))
                .max(1);
                let _ = self.markov_brain.observe_transition(
                    s_before,
                    aff_hash,
                    s_after,
                    1,
                    if receipt.passed { 0 } else { 32_768 },
                    if receipt.passed { 24_576 } else { 0 },
                );
                self.executive.frame.active_card = Some(trial_id.to_string());
                self.executive.frame.active_capability = Some(binding_key.clone());
                self.executive.frame.permission = mode;
                self.executive.frame.vetoed_affordance_id = self
                    .executive
                    .livelock_watchdog
                    .observe_and_detect_livelock(
                        s_after,
                        aff_hash,
                        u64::from(receipt.passes_in_a_row),
                    );
                let out = serde_json::json!({
                    "ok": true,
                    "dry_run": dry_run,
                    "verdict": verdict,
                    "receipt": receipt,
                    "cleanup_verified": cleanup_verified,
                    "counted_for_calibration": true,
                    "burst": burst_summary,
                    "looks_sent": looks_sent,
                    "aimed_at": aimed_at,
                });
                if let Some(dir) = evidence_dir.as_ref() {
                    let _ = std::fs::write(dir.join("trial.json"), out.to_string());
                }
                out.to_string()
            }
            Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
        }
    }

    /// Executes a declarative `games/<slug>/curriculum.json` (or inline `"curriculum"`) through
    /// [`Self::handle_run_card_trial`], halting immediately on `Stall`, dirty cleanup, or hard-stop.
    fn handle_run_curriculum(&mut self, parsed: &serde_json::Value, now_ms: u64) -> String {
        use crate::calibration_runner::CurriculumSpec;

        let slug = parsed
            .get("slug")
            .and_then(|v| v.as_str())
            .or(self.selected_workspace.as_deref())
            .unwrap_or("")
            .to_string();
        let spec: CurriculumSpec = if let Some(inline) = parsed.get("curriculum") {
            match serde_json::from_value(inline.clone()) {
                Ok(s) => s,
                Err(e) => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("invalid inline curriculum: {e}")
                    })
                    .to_string()
                }
            }
        } else {
            let Some(gdir) = self.mcp.games_dir() else {
                return serde_json::json!({ "ok": false, "error": "games_dir-not-configured" })
                    .to_string();
            };
            let path = gdir.join(&slug).join("curriculum.json");
            let raw = match std::fs::read_to_string(&path) {
                Ok(r) => r,
                Err(e) => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("read '{}': {e}", path.display())
                    })
                    .to_string()
                }
            };
            match serde_json::from_str(&raw) {
                Ok(s) => s,
                Err(e) => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("parse curriculum.json: {e}")
                    })
                    .to_string()
                }
            }
        };

        let stage_filter = parsed.get("stage_id").and_then(|v| v.as_str());
        let dry_run = parsed
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let mode = parsed
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("Calibrate");

        let mut trial_results = Vec::new();
        let mut halted_reason: Option<String> = None;

        'outer: for stage in &spec.stages {
            if let Some(want) = stage_filter {
                if stage.stage_id != want {
                    continue;
                }
            }
            for trial in &stage.trials {
                let mut req = serde_json::json!({
                    "command": "run-card",
                    "slug": slug,
                    "mode": mode,
                    "dry_run": dry_run,
                    "trial_id": trial.trial_id,
                    "hold_ms": trial.hold_ms,
                    "settle_ms": trial.settle_ms,
                    "require_drop_ahead_safe": trial.require_drop_ahead_safe,
                    "grader": trial.grader,
                    "stall_after": spec.stall_after,
                });
                if let Some(ref aid) = trial.action_id {
                    req["action_id"] = serde_json::json!(aid);
                }
                if let Some(ref rel) = trial.relative_look {
                    req["relative_look"] = serde_json::json!(rel);
                }
                // Live settings the caller gives once for the whole curriculum.
                for key in [
                    "hwnd",
                    "evidence_dir",
                    "countdown_ms",
                    "wait_for_focus_ms",
                    "resume",
                ] {
                    if let Some(v) = parsed.get(key) {
                        req[key] = v.clone();
                    }
                }
                if let Some(ref lbl) = trial.click_label {
                    req["click_label"] = serde_json::json!(lbl);
                }
                if let Some(w) = parsed.get("width") {
                    req["width"] = w.clone();
                }
                if let Some(h) = parsed.get("height") {
                    req["height"] = h.clone();
                }
                if let Some(b) = parsed.get("before_bgra") {
                    req["before_bgra"] = b.clone();
                }
                if let Some(a) = parsed.get("after_bgra") {
                    req["after_bgra"] = a.clone();
                }
                if let Some(m) = parsed.get("manifest_json") {
                    req["manifest_json"] = m.clone();
                }

                let rep_raw = self.handle_run_card_trial(&req, now_ms);
                let rep_val: serde_json::Value = serde_json::from_str(&rep_raw).unwrap_or_default();
                let ok = rep_val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                let stalled = rep_val
                    .get("receipt")
                    .and_then(|r| r.get("stalled"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                // Every completed trial reports `cleanup_verified` itself (a dry run has no receipt).
                let cleanup_ok = rep_val
                    .get("cleanup_verified")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                trial_results.push(serde_json::json!({
                    "stage_id": stage.stage_id,
                    "trial_id": trial.trial_id,
                    "result": rep_val,
                }));
                if !ok || stalled || !cleanup_ok || self.stopped || self.ll_latched() {
                    halted_reason = Some(if !ok {
                        String::from("trial-dispatch-or-precondition-error")
                    } else if stalled {
                        String::from("trial-stalled")
                    } else if !cleanup_ok {
                        String::from("dirty-cleanup")
                    } else {
                        String::from("host-stopped-or-takeover")
                    });
                    break 'outer;
                }
            }
        }

        serde_json::json!({
            "ok": halted_reason.is_none(),
            "game_id": spec.game_id,
            "halted_reason": halted_reason,
            "trials_executed": trial_results.len(),
            "trial_results": trial_results,
        })
        .to_string()
    }

    /// `actuate-manifest-action`, as its own method so `measured-step` can call it without
    /// re-entering `handle_command`: that function's frame is large enough that nesting it
    /// overflowed the main thread's stack (live, 2026-12-09).
    fn handle_actuate_manifest_action(
        &mut self,
        parsed: &serde_json::Value,
        now_ms: u64,
    ) -> String {
        if self.stopped || self.paused {
            return serde_json::json!({ "ok": false, "error": "host-paused-or-stopped" })
                .to_string();
        }
        let wants_live = !parsed
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        // A dry run sends nothing, so it never waits: it refuses on any latch as before.
        if !wants_live && self.ll_latched() {
            return serde_json::json!({ "ok": false, "error": "ll-hook-takeover-or-hard-stop" })
                .to_string();
        }
        if self.lease.is_none() {
            return serde_json::json!({ "ok": false, "error": "os-lease-not-held" }).to_string();
        }
        let hwnd = parsed
            .get("hwnd")
            .and_then(|v| v.as_u64())
            .or(self.connected_hwnd)
            .unwrap_or(0);
        if hwnd == 0 {
            return serde_json::json!({ "ok": false, "error": "invalid-hwnd" }).to_string();
        }
        if wants_live {
            if let Err(e) = self.guarded_resume(hwnd, &parsed) {
                return serde_json::json!({ "ok": false, "error": e }).to_string();
            }
        }
        let action_id = parsed
            .get("action_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let slug = parsed
            .get("slug")
            .and_then(|v| v.as_str())
            .or(self.selected_workspace.as_deref())
            .unwrap_or("");
        // A caller-supplied manifest declares its own bindings "Verified", so live
        // dispatch takes bindings only from the workspace manifest on disk.
        let live = !parsed
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if live && parsed.get("manifest_json").is_some() {
            return serde_json::json!({
                "ok": false,
                "error": "manifest_json is dry-run only; live dispatch uses the workspace manifest"
            })
            .to_string();
        }
        let manifest = if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
            match maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw) {
                Ok(m) => m,
                Err(e) => {
                    return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                        .to_string()
                }
            }
        } else {
            match self.mcp.read_workspace_manifest(slug) {
                Ok(m) => m,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            }
        };
        if let Err(e) = manifest.validate_live_qualification_ready() {
            return serde_json::json!({ "ok": false, "error": e }).to_string();
        }
        let dry_run = parsed
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
            self.lease_generation.max(1),
            "rust-job-deck-host",
            now_ms,
            5_000,
        );
        if dry_run {
            let mock = std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
            let act = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
                mock.clone(),
                crate::safe_input_actuator::SafeActuatorConfig::default(),
            );
            match act.dispatch_verified_manifest_action(&manifest, action_id, hwnd, &lease_tok, now_ms) {
                        Ok(()) => serde_json::json!({ "ok": true, "dry_run": true, "action_id": action_id, "events": mock.recorded_events().len() }).to_string(),
                        Err(e) => serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string(),
                    }
        } else {
            if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                // Allow `wait_for_focus_ms` (default 60s) only when target identity is valid
                // and at most pre-focus `human_takeover` (not `hard_stop` or `target-identity:`) latched.
                let only_takeover = err == "ll-hook-takeover-or-hard-stop"
                    && !self
                        .ll_hook_state
                        .hard_stop
                        .load(std::sync::atomic::Ordering::Acquire);
                if !only_takeover {
                    return serde_json::json!({ "ok": false, "error": err }).to_string();
                }
            }
            let wait_for_focus_ms = parsed
                .get("wait_for_focus_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(
                crate::safe_input_actuator::SafeActuatorConfig::DEFAULT_WAIT_FOR_FOCUS_TIMEOUT_MS,
            );
            let countdown_ms = parsed
                .get("countdown_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(
                crate::safe_input_actuator::SafeActuatorConfig::DEFAULT_PRE_DISPATCH_COUNTDOWN_MS,
            );
            // Wait for foreground focus up to `wait_for_focus_ms` (default 60,000 ms), then run
            // `countdown_ms` (default 3,000 ms) sustained quiet countdown when a real monotonic
            // host clock is injected (`--serve-pipe` / `--run-host`).
            if let Some(ref host_clock) = self.host_clock_ms {
                let clock = || host_clock();
                if let Err(e) = self.live_actuator.wait_for_foreground_and_countdown(
                    hwnd,
                    wait_for_focus_ms,
                    0,
                    clock,
                    || {
                        self.stopped
                            || self.paused
                            || self
                                .ll_hook_state
                                .hard_stop
                                .load(std::sync::atomic::Ordering::Acquire)
                    },
                ) {
                    return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                        .to_string();
                }
                // Clear pre-focus mouse movement only if hard_stop is false, then enforce full
                // `countdown_ms` sustained quiet with live takeover/focus verification.
                if countdown_ms > 0
                    && !self
                        .ll_hook_state
                        .hard_stop
                        .load(std::sync::atomic::Ordering::Acquire)
                {
                    self.ll_hook_state
                        .human_takeover
                        .store(false, std::sync::atomic::Ordering::Release);
                    if let Err(e) = self.live_actuator.wait_for_foreground_and_countdown(
                        hwnd,
                        wait_for_focus_ms,
                        countdown_ms,
                        clock,
                        || self.stopped || self.paused || self.ll_latched(),
                    ) {
                        return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                            .to_string();
                    }
                }
            }
            if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                return serde_json::json!({ "ok": false, "error": err }).to_string();
            }
            let default_hold_ms = if action_id == "MoveForward" && self.host_clock_ms.is_some() {
                75
            } else {
                0
            };
            let hold_ms = parsed
                .get("hold_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(default_hold_ms)
                .min(5_000);
            let hold_res = if let Some(ref host_clock) = self.host_clock_ms {
                self.live_actuator
                    .dispatch_verified_manifest_action_with_hold(
                        &manifest,
                        action_id,
                        hwnd,
                        &lease_tok,
                        now_ms,
                        hold_ms,
                        || host_clock(),
                        || self.stopped || self.paused || self.ll_latched(),
                    )
            } else {
                self.live_actuator
                    .dispatch_verified_manifest_action(
                        &manifest, action_id, hwnd, &lease_tok, now_ms,
                    )
                    .map(|()| 0)
            };
            match hold_res {
                Ok(held_ms) => serde_json::json!({
                    "ok": true,
                    "dry_run": false,
                    "action_id": action_id,
                    "wait_for_focus_ms": wait_for_focus_ms,
                    "countdown_ms": countdown_ms,
                    "held_ms": held_ms,
                })
                .to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string(),
            }
        }
    }

    /// The pack's learned live coordinate font (`<games>/<slug>/position-font-live.json`), used
    /// by `read-position` and the `position_moved` grader as the second, independent reader.
    fn live_position_font(&self, slug: &str) -> Result<crate::position_hud::PositionFont, String> {
        let path = self
            .mcp
            .games_dir()
            .map(|g| g.join(slug).join("position-font-live.json"))
            .ok_or("games_dir not configured")?;
        std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
            .map_err(|e| format!("no usable position font at {}: {e}", path.display()))
    }

    /// `read-position`: the game's coordinates from two fresh host frames; zero input. Each
    /// frame is read by tiled OCR, OCR of the clean row ink, and the pack's learned glyph font
    /// (`<games>/<slug>/position-font-live.json`); a frame counts per
    /// [`crate::position_hud::PositionReads::checked`], and `xyz` is set only when both frames
    /// count and agree. No font file: refused.
    fn handle_read_position(&self, parsed: &serde_json::Value) -> String {
        #[cfg(windows)]
        {
            let Some(ref cap) = self.wgc_capturer else {
                return serde_json::json!({ "ok": false, "error": "capture-not-open" }).to_string();
            };
            let slug = parsed
                .get("slug")
                .and_then(|v| v.as_str())
                .or(self.selected_workspace.as_deref())
                .unwrap_or("minecraft");
            let font = match self.live_position_font(slug) {
                Ok(f) => f,
                Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
            };
            let evidence_dir = parsed
                .get("evidence_dir")
                .and_then(|v| v.as_str())
                .map(std::path::PathBuf::from);
            let mut reads = Vec::with_capacity(2);
            let mut checked: Vec<Option<[i32; 3]>> = Vec::with_capacity(2);
            for i in 0..2 {
                let fr = match cap.grab_fresh_frame_with_timeout(2_000) {
                    Ok((Some(fr), _)) => fr,
                    Ok((None, _)) => {
                        return serde_json::json!({ "ok": false, "error": "no-fresh-frame" })
                            .to_string()
                    }
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                };
                if let Some(dir) = evidence_dir.as_ref() {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = std::fs::write(
                        dir.join(format!("position_{i}_{}x{}.bgra", fr.width, fr.height)),
                        &fr.bgra,
                    );
                }
                let r =
                    crate::position_hud::read_position_both(&fr.bgra, fr.width, fr.height, &font);
                reads.push(serde_json::json!(r));
                checked.push(r.checked());
            }
            let xyz = match checked.as_slice() {
                [Some(a), Some(b)] if a == b => Some(*a),
                _ => None,
            };
            serde_json::json!({ "ok": true, "xyz": xyz, "reads": reads, "reader": "tiled-ocr+font" })
                .to_string()
        }
        #[cfg(not(windows))]
        {
            serde_json::json!({ "ok": false, "error": "read-position needs Windows capture" })
                .to_string()
        }
    }

    /// `mem-scan` (see the command arm). The position comes from `read-position` (two fresh
    /// frames, two independent readers, must agree), so every surviving address is confirmed
    /// by the screen, not inferred.
    #[cfg(windows)]
    fn handle_mem_scan(&mut self, parsed: &serde_json::Value) -> String {
        use crate::memory_scan as ms;
        let fail = |e: String| serde_json::json!({ "ok": false, "error": e }).to_string();
        let Some(hwnd) = parsed.get("hwnd").and_then(|v| v.as_u64()) else {
            return fail("hwnd required".into());
        };
        let op = parsed.get("op").and_then(|v| v.as_str()).unwrap_or("first");
        let pid = ms::pid_for_hwnd(hwnd);
        if pid == 0 {
            return fail(format!("window {hwnd} has no process"));
        }
        let Some(exe) = crate::bedrock_codex::process_image_for_hwnd(hwnd) else {
            return fail("no process image".into());
        };
        let entries = ms::install_entries(&exe);
        let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
        let verdict = maelstrom_core::engine_profiler::detect_anticheat_and_clamp_detent(&refs, 2);
        if verdict.max_allowed_detent < 2 {
            return serde_json::json!({
                "ok": false,
                "error": "anti-cheat detected: memory reads refused",
                "anticheat": format!("{:?}", verdict.classification),
            })
            .to_string();
        }
        let scanner = match ms::ProcessScanner::open(pid) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let show = |cands: &[u64]| -> Vec<serde_json::Value> {
            cands
                .iter()
                .take(24)
                .map(|&a| serde_json::json!({ "addr": format!("0x{a:X}"), "xyz": scanner.read_triple(a) }))
                .collect()
        };
        if op == "dump" {
            // Raw view of up to 4 KB at `addr`: each 4-byte word as f32 and u32, for working
            // out an entity record's layout (health, type id, pointers) by hand.
            let Some(addr) = parsed
                .get("addr")
                .and_then(|v| v.as_str())
                .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            else {
                return fail("addr (hex string) required".into());
            };
            let len = parsed
                .get("len")
                .and_then(|v| v.as_u64())
                .unwrap_or(256)
                .min(4096) as usize
                & !3;
            let mut buf = vec![0u8; len];
            if !scanner.read_into(addr, &mut buf) {
                return fail(format!("0x{addr:X} unreadable"));
            }
            let words: Vec<serde_json::Value> = buf
                .chunks_exact(4)
                .enumerate()
                .map(|(i, w)| {
                    let b = [w[0], w[1], w[2], w[3]];
                    let f = f32::from_le_bytes(b);
                    serde_json::json!({
                        "off": format!("0x{:X}", i * 4),
                        "f32": if f.is_finite() && f.abs() < 1e7 && (f == 0.0 || f.abs() > 1e-4) { Some(f) } else { None },
                        "u32": u32::from_le_bytes(b),
                    })
                })
                .collect();
            return serde_json::json!({ "ok": true, "addr": format!("0x{addr:X}"), "words": words }).to_string();
        }
        if op == "pointers" {
            // Backward pointer search to a pointer stored in the executable, from `targets`
            // (hex addresses, e.g. the start of an entity array) or else from the surviving
            // scan candidates; each path is followed forward now and kept only if it lands
            // on one of those addresses.
            let explicit: Option<Vec<u64>> =
                parsed.get("targets").and_then(|t| t.as_array()).map(|a| {
                    let mut v: Vec<u64> = a
                        .iter()
                        .filter_map(|x| x.as_str())
                        .filter_map(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
                        .collect();
                    v.sort_unstable();
                    v
                });
            let cands = match (explicit, self.mem_scan.clone()) {
                (Some(t), _) if !t.is_empty() => t,
                (_, Some((p, c))) if p == pid => c,
                _ => {
                    return fail(
                        "no targets and no candidates of this process; run op first and next"
                            .into(),
                    )
                }
            };
            let Some(module) = scanner.main_module() else {
                return fail("main module not found".into());
            };
            let depth = parsed
                .get("levels")
                .and_then(|v| v.as_u64())
                .unwrap_or(3)
                .clamp(1, 4) as usize;
            let max_off = parsed
                .get("max_offset")
                .and_then(|v| v.as_u64())
                .unwrap_or(ms::MAX_FIELD_OFFSET);
            let mut levels: Vec<Vec<ms::PointerHit>> = Vec::new();
            let mut targets = cands.clone();
            let mut sizes = Vec::new();
            for _ in 0..depth {
                let hits = scanner.pointers_to(&targets, max_off);
                sizes.push(hits.len());
                targets = hits.iter().map(|h| h.at).collect();
                levels.push(hits);
                if targets.is_empty() {
                    break;
                }
            }
            let paths = ms::assemble_paths(&levels, module, 64);
            let verified: Vec<serde_json::Value> = paths
                .iter()
                .filter_map(|path| {
                    let lands = scanner.follow(module.0, path)?;
                    let xyz = scanner.read_triple(lands)?;
                    cands.binary_search(&lands).ok()?;
                    Some(serde_json::json!({
                        "rva": format!("0x{:X}", path.rva),
                        "offsets": path.offsets.iter().map(|o| format!("0x{o:X}")).collect::<Vec<_>>(),
                        "lands": format!("0x{lands:X}"),
                        "xyz": xyz,
                    }))
                })
                .collect();
            return serde_json::json!({
                "ok": true,
                "op": "pointers",
                "module_base": format!("0x{:X}", module.0),
                "module_size": module.1,
                "level_hits": sizes,
                "paths_found": paths.len(),
                "paths_verified": verified,
                "first_level": levels.first().map(|l| l.iter().take(32).map(|h| serde_json::json!({"at": format!("0x{:X}", h.at), "value": format!("0x{:X}", h.value), "offset": format!("0x{:X}", h.offset)})).collect::<Vec<_>>()).unwrap_or_default(),
            })
            .to_string();
        }
        // Where `area` centres: an explicit `center` [x,y,z]; else a static pointer path
        // (`path`: {rva, offsets} hex strings, as `pointers` reports it) followed now; else the
        // screen position. Memory needs no focus, so a paused game can still be read.
        let center = |host: &Self, scanner: &ms::ProcessScanner| -> Result<[f32; 3], String> {
            if let Some(c) = parsed
                .get("center")
                .and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok())
            {
                return Ok(c);
            }
            let hex = |v: &serde_json::Value| {
                v.as_str()
                    .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            };
            if let Some(p) = parsed.get("path") {
                let rva = p.get("rva").and_then(hex).ok_or("path.rva missing")?;
                let offsets: Vec<u64> = p
                    .get("offsets")
                    .and_then(|o| o.as_array())
                    .map(|a| a.iter().filter_map(hex).collect())
                    .unwrap_or_default();
                let (base, _) = scanner.main_module().ok_or("main module not found")?;
                let path = ms::PointerPath {
                    rva,
                    offsets,
                    target: 0,
                };
                let at = scanner
                    .follow(base, &path)
                    .ok_or("pointer path unreadable")?;
                return scanner
                    .read_triple(at)
                    .ok_or_else(|| "position unreadable".to_string());
            }
            let read: serde_json::Value =
                serde_json::from_str(&host.handle_read_position(parsed)).unwrap_or_default();
            read.get("xyz")
                .and_then(|v| serde_json::from_value::<[i32; 3]>(v.clone()).ok())
                .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
                .ok_or_else(|| "screen position not read (both frames must agree)".to_string())
        };
        if op == "area" {
            // Every position triple within `radius` blocks of the screen position (y within
            // `y_below`/`y_above`), grouped into clusters: entity component arrays show up as
            // clusters with a fixed stride. Read-only; candidates for `next` are untouched.
            let r = parsed
                .get("radius")
                .and_then(|v| v.as_f64())
                .unwrap_or(48.0) as f32;
            let below = parsed
                .get("y_below")
                .and_then(|v| v.as_f64())
                .unwrap_or(3.0) as f32;
            let above = parsed
                .get("y_above")
                .and_then(|v| v.as_f64())
                .unwrap_or(4.0) as f32;
            let c = match center(self, &scanner) {
                Ok(c) => c,
                Err(e) => return fail(e),
            };
            let area = ms::TripleBounds {
                lo: [c[0] - r, c[1] - below, c[2] - r],
                hi: [c[0] + r, c[1] + above, c[2] + r],
            };
            let (hits, bytes, regions) = scanner.first_scan(&area);
            let mut clusters = ms::cluster_hits(
                &hits,
                parsed
                    .get("max_gap")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0x400),
            );
            clusters.sort_by_key(|k| std::cmp::Reverse(k.count));
            let top: Vec<serde_json::Value> = clusters
                .iter()
                .take(
                    parsed
                        .get("clusters")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(24) as usize,
                )
                .map(|k| {
                    let samples: Vec<_> = hits
                        .iter()
                        .filter(|&&a| a >= k.start && a <= k.end)
                        .take(8)
                        .map(|&a| serde_json::json!([format!("0x{a:X}"), scanner.read_triple(a)]))
                        .collect();
                    serde_json::json!({
                        "start": format!("0x{:X}", k.start),
                        "count": k.count,
                        "stride": format!("0x{:X}", k.stride),
                        "samples": samples,
                    })
                })
                .collect();
            return serde_json::json!({
                "ok": true,
                "op": "area",
                "center": c,
                "hits": hits.len(),
                "clusters_total": clusters.len(),
                "bytes_scanned": bytes,
                "regions": regions,
                "clusters": top,
            })
            .to_string();
        }
        if op == "entities" {
            // Bedrock's per-entity hitbox array, found from a static pointer path to its
            // first record (`path`, as `pointers` reports it) or an explicit `addr`; each
            // record gives the feet position, box size and velocity, and the codex
            // (`<games>/<slug>/entities.json`) names the kinds whose collision box (or a baby's,
            // at half size) matches. The size narrows the kind; it does not prove it.
            let hex = |v: &serde_json::Value| {
                v.as_str()
                    .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            };
            let start = if let Some(a) = parsed.get("addr").and_then(hex) {
                a
            } else if let Some(p) = parsed.get("path") {
                let Some(rva) = p.get("rva").and_then(hex) else {
                    return fail("path.rva missing".into());
                };
                let offsets: Vec<u64> = p
                    .get("offsets")
                    .and_then(|o| o.as_array())
                    .map(|a| a.iter().filter_map(hex).collect())
                    .unwrap_or_default();
                let Some((base, _)) = scanner.main_module() else {
                    return fail("main module not found".into());
                };
                match scanner.follow(
                    base,
                    &ms::PointerPath {
                        rva,
                        offsets,
                        target: 0,
                    },
                ) {
                    Some(a) => a,
                    None => return fail("pointer path unreadable".into()),
                }
            } else {
                // No address given: reuse this session's located array if it still holds
                // records, else locate it by content around the player (one full area scan).
                let stride = parsed
                    .get("stride")
                    .and_then(|v| v.as_u64())
                    .map(|s| s as usize)
                    .unwrap_or(ms::BEDROCK_HITBOX_STRIDE);
                let still_valid = |a: u64| {
                    let mut b = vec![0u8; stride];
                    scanner.read_into(a, &mut b) && ms::parse_hitbox_records(&b, stride).len() == 1
                };
                match self.entity_array {
                    Some((p, a))
                        if p == pid
                            && !parsed
                                .get("relocate")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                            && still_valid(a) =>
                    {
                        a
                    }
                    _ => {
                        let c = match center(self, &scanner) {
                            Ok(c) => c,
                            Err(e) => return fail(e),
                        };
                        let r = parsed
                            .get("radius")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(64.0) as f32;
                        let area = ms::TripleBounds {
                            lo: [c[0] - r, c[1] - 4.0, c[2] - r],
                            hi: [c[0] + r, c[1] + 4.0, c[2] + r],
                        };
                        let (hits, _, _) = scanner.first_scan(&area);
                        let found = ms::locate_hitbox_array(&hits, stride, 2, |a, len| {
                            let mut b = vec![0u8; len];
                            scanner.read_into(a, &mut b).then_some(b)
                        });
                        let Some((a, _)) = found else {
                            return fail(format!(
                                "no hitbox array among {} triples near the player",
                                hits.len()
                            ));
                        };
                        self.entity_array = Some((pid, a));
                        a
                    }
                }
            };
            let stride = parsed
                .get("stride")
                .and_then(|v| v.as_u64())
                .map(|s| s as usize)
                .unwrap_or(ms::BEDROCK_HITBOX_STRIDE);
            let max = parsed
                .get("max")
                .and_then(|v| v.as_u64())
                .unwrap_or(256)
                .min(1024) as usize;
            let mut buf = vec![0u8; stride * max];
            let mut got = 0;
            for chunk in buf.chunks_mut(stride * 16) {
                if !scanner.read_into(start + got as u64, chunk) {
                    break;
                }
                got += chunk.len();
            }
            let records = ms::parse_hitbox_records(&buf[..got], stride);
            let slug = parsed
                .get("slug")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft");
            let codex: Vec<(String, [f64; 2])> = self
                .mcp
                .games_dir()
                .and_then(|g| std::fs::read_to_string(g.join(slug).join("entities.json")).ok())
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v.get("entries").and_then(|e| e.as_array()).cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|e| {
                    let id = e
                        .get("id")?
                        .as_str()?
                        .trim_start_matches("minecraft:")
                        .to_string();
                    let b = e.get("collision_box")?.as_array()?;
                    Some((id, [b.first()?.as_f64()?, b.get(1)?.as_f64()?]))
                })
                .collect();
            // Tolerance: the box is stored as f32 corners, so sizes carry ~1e-6 error; 0.011
            // still separates neighbouring vanilla sizes (e.g. 0.6x1.8 player vs 0.6x1.9 zombie).
            let kinds = |w: f64, h: f64| -> Vec<String> {
                let near = |a: f64, b: f64| (a - b).abs() < 0.011;
                let mut k: Vec<String> = codex
                    .iter()
                    .filter(|(_, s)| near(s[0], w) && near(s[1], h))
                    .map(|(id, _)| id.clone())
                    .collect();
                k.extend(
                    codex
                        .iter()
                        .filter(|(_, s)| near(s[0] / 2.0, w) && near(s[1] / 2.0, h))
                        .map(|(id, _)| format!("baby {id}")),
                );
                k
            };
            let list: Vec<serde_json::Value> = records
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let [w, h] = r.size();
                    serde_json::json!({
                        "slot": i,
                        "feet": r.feet(),
                        "size": [w, h],
                        "velocity": r.velocity,
                        "kinds": kinds(w as f64, h as f64),
                    })
                })
                .collect();
            return serde_json::json!({
                "ok": true,
                "op": "entities",
                "start": format!("0x{start:X}"),
                "count": list.len(),
                "codex_kinds": codex.len(),
                "entities": list,
            })
            .to_string();
        }
        if op == "values" {
            // Single-value differential search (health and other scalar stats). `pass`:
            // "first" scans for f32 values in [`lo`, `hi`] (or exactly `value`); then
            // "decreased" / "increased" / "changed" / "unchanged" / "within" (needs `lo`, `hi`)
            // keep the candidates whose value moved that way since the previous pass.
            let pass = parsed
                .get("pass")
                .and_then(|v| v.as_str())
                .unwrap_or("first");
            let num = |k: &str| parsed.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
            let (lo, hi) = match (num("lo"), num("hi"), num("value")) {
                (Some(l), Some(h), _) => (l, h),
                (_, _, Some(v)) => (v, v),
                _ => (f32::NAN, f32::NAN),
            };
            let cands = if pass == "first" {
                if lo.is_nan() {
                    return fail("first pass needs value or lo and hi".into());
                }
                scanner.first_value_scan(lo, hi)
            } else {
                let Some((p, prev)) = self.mem_values.take() else {
                    return fail("no earlier values pass; run pass first".into());
                };
                if p != pid {
                    return fail("values belong to another process".into());
                }
                let change = match pass {
                    "decreased" => ms::ValueChange::Decreased,
                    "increased" => ms::ValueChange::Increased,
                    "changed" => ms::ValueChange::Changed,
                    "unchanged" => ms::ValueChange::Unchanged,
                    "within" if !lo.is_nan() => ms::ValueChange::Within(lo, hi),
                    other => {
                        self.mem_values = Some((p, prev));
                        return fail(format!("unknown pass {other:?}"));
                    }
                };
                ms::refine_values(&prev, change, |a| scanner.read_f32(a))
            };
            let listed: Vec<serde_json::Value> = cands
                .iter()
                .take(32)
                .map(|&(a, v)| serde_json::json!([format!("0x{a:X}"), v]))
                .collect();
            let count = cands.len();
            self.mem_values = Some((pid, cands));
            return serde_json::json!({ "ok": true, "op": "values", "pass": pass, "count": count, "candidates": listed })
                .to_string();
        }
        if op == "show" {
            let cands = self
                .mem_scan
                .as_ref()
                .map(|(_, c)| c.clone())
                .unwrap_or_default();
            return serde_json::json!({ "ok": true, "count": cands.len(), "candidates": show(&cands) })
                .to_string();
        }
        let read: serde_json::Value =
            serde_json::from_str(&self.handle_read_position(parsed)).unwrap_or_default();
        let Some(xyz) = read
            .get("xyz")
            .and_then(|v| serde_json::from_value::<[i32; 3]>(v.clone()).ok())
        else {
            return serde_json::json!({ "ok": false, "error": "screen position not read (both frames must agree)", "read": read })
                .to_string();
        };
        let bounds = ms::TripleBounds::around_block(xyz);
        let (cands, extra) = match (op, self.mem_scan.take()) {
            ("next", Some((p, prev))) if p == pid => {
                let before = prev.len();
                (
                    scanner.next_scan(&prev, &bounds),
                    serde_json::json!({ "before": before }),
                )
            }
            ("next", _) => return fail("no earlier scan of this process; run op first".into()),
            _ => {
                let (hits, bytes, regions) = scanner.first_scan(&bounds);
                (
                    hits,
                    serde_json::json!({ "bytes_scanned": bytes, "regions": regions }),
                )
            }
        };
        let count = cands.len();
        let listed = show(&cands);
        self.mem_scan = Some((pid, cands));
        serde_json::json!({
            "ok": true,
            "op": op,
            "screen_xyz": xyz,
            "count": count,
            "detail": extra,
            "candidates": listed,
        })
        .to_string()
    }

    pub fn handle_command(&mut self, request_json: &str, now_ms: u64) -> String {
        let parsed: serde_json::Value = match serde_json::from_str(request_json) {
            Ok(v) => v,
            Err(e) => {
                return serde_json::json!({
                    "schemaVersion": WIRE_SCHEMA_VERSION,
                    "ok": false,
                    "error": format!("invalid-json: {e}")
                })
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
            "capabilities" => {
                const PIPE_COMMANDS: &[&str] = &[
                    "ping",
                    "capabilities",
                    "state",
                    "status",
                    "snapshot",
                    "catalog",
                    "os-capabilities",
                    "workspaces",
                    "inspect-workspace",
                    "query-replay-index",
                    "adapter-list",
                    "adapter-inspect",
                    "adapter-select",
                    "adapter-validate",
                    "adapter-pin",
                    "adapter-promote",
                    "adapter-test-sensor",
                    "evaluate-sensors",
                    "actuate-manifest-action",
                    "actuate-relative-look",
                    "steer-relative-look",
                    "cleanup-verify",
                    "preflight-window",
                    "host-tick",
                    "deck-list",
                    "deck-add",
                    "deck-remove",
                    "deck-clear",
                    "deck-encode",
                    "deck-decode",
                    "deck-plan-garden",
                    "deck-plan-daily",
                    "connect",
                    "disconnect",
                    "pause",
                    "resume",
                    "stop",
                    "step",
                    "journal",
                    "lookup-request",
                    "reconciled-interrupted",
                    "lease-status",
                    "lease-acquire",
                    "lease-release",
                    "lease-revoke-generation",
                    "ll-hook-status",
                    "ll-hook-reset",
                    "capture-open",
                    "capture-close",
                    "capture-frame-meta",
                    "audio-loopback-config",
                    "audio-loopback-status",
                    "audio-loopback-start",
                    "audio-loopback-stop",
                    "audio-cue-probe",
                    "audio-ring-push",
                    "wgc-supported",
                    "ocr-available",
                    "ui-inspect",
                    "preflight-exe",
                    "wasm-probe",
                    "validate-decision-record",
                    "combat-evaluate",
                    "knowledge-query",
                    "w101-decode-pose",
                    "w101-decode-zone",
                    "w101-decode-duel",
                    "w101-decode-registry-identity",
                    "w101-pet-dance-exit-eval",
                    "w101-scoped-hook-dryrun",
                    "w101-fishing-step",
                    "w101-gardening-status",
                    "w101-parse-quest-intent",
                    "w101-fetch-quest-plan-step",
                    "w101-fetch-quest-reset",
                    "w101-detect-quest-arrow",
                    "leaf-execute-sequence",
                    "autofill-skeleton",
                    "onboard-start",
                    "onboard-status",
                    "onboard-stop",
                    "adapter-pin-fingerprint",
                    "register-sensor-template",
                    "fn-request-eval",
                    "ui-menu-traverse",
                    "plc-rung-dryrun",
                    "watchdog-escalate",
                    "shadow-record",
                    "evidence-chain-upsert",
                    "evidence-chain-query",
                    "multi-radix-canvas",
                    "ai-utility-adjudicate",
                    "soak-sandbox-run",
                    "scheduler-pacing-eval",
                    "boss-key-f12",
                    "egress-policy-check",
                    "card-stack-step",
                    "hdc-som-classify",
                    "differential-lineage-eval",
                    "target-track-step",
                    "mpck-inspect",
                    "mpck-verify",
                    "mpck-verify-sidecars",
                    "mpck-diff",
                    "mpck-pack-workspace",
                    "mpck-convert-si",
                    "repro-redact-text",
                    "replay-purge-expired",
                    "dst-soak-replay",
                    "dst-multi-game",
                    "conformal-drift-eval",
                    "replay-scorecard-eval",
                    "anytime-budget-eval",
                    "multiview-hardflow-eval",
                    "hardware-profile",
                    "replay-export-timeline",
                    "build-spec-validate",
                    "portfolio-schedule-eval",
                    "mpck-inspect-routines",
                    "virtual-gamepad-report",
                    "local-inference-probe",
                    "data-load-workspace-knowledge",
                    "data-knowledge-summary",
                    "data-ingest-adapter-snapshot",
                    "data-subscriber-readback",
                    "data-snapshot",
                    "data-subscribe",
                    "data-poll-subscriber",
                    "data-unsubscribe",
                    "client-build-status",
                    "client-build-capture-baseline",
                    "qualify-pack",
                    "recording-env-import",
                    "recording-env-publish",
                    "recording-env-dispatch",
                    "mpck-invoke-wasm",
                    "shadow-ecs-tick",
                    "run-card",
                    "compile-codex",
                    "mem-scan",
                    "run-curriculum",
                    "override-actuate",
                    "host-reload",
                    "resolve-menu-label",
                    "autocalibrate-step",
                    "sqcf-generate",
                    "gamer-governor-eval",
                    "markov-troubleshoot-eval",
                ];
                serde_json::json!({
                    "schemaVersion": WIRE_SCHEMA_VERSION,
                    "ok": true,
                    "error": null,
                    "host": "rust-job-deck-host",
                    "commands": PIPE_COMMANDS,
                    "result": {
                        "schemaVersion": WIRE_SCHEMA_VERSION,
                        "host": "rust-job-deck-host",
                        "commands": PIPE_COMMANDS,
                        "facts": ["zone.name", "combat.active", "position.x", "position.y", "position.z"],
                        "routines": self.deck,
                        "liveQualified": false,
                        "note": "Catalog availability is not session readiness or permission.",
                    },
                })
                .to_string()
            }
            "state" | "status" => {
                let mode = if self.lease.is_some() {
                    "leased"
                } else {
                    "observe"
                };
                let lease_owner = self.lease.as_ref().map(|l| l.owner());
                let reconciled_interrupted_count = self.scheduler.reconciled_interrupted().len();
                let damaged_journal_count = self.scheduler.damaged_journals().len();
                let dispatch_snapshot = self.dispatch_supervisor.snapshot(
                    now_ms as f64,
                    self.lease.is_some() && !self.ll_latched(),
                    self.recovery_notice_exists(),
                );
                let shared_user_lease = self.user_lease_root.is_some();
                serde_json::json!({
                    "schemaVersion": WIRE_SCHEMA_VERSION,
                    "ok": true,
                    "error": null,
                    "mode": mode,
                    "connected_hwnd": self.connected_hwnd,
                    "selected_workspace": self.selected_workspace,
                    "audio_loopback_pid": self.audio_loopback_pid,
                    "lease_owner": lease_owner,
                    "shared_user_lease": shared_user_lease,
                    "paused": self.paused,
                    "stopped": self.stopped,
                    "dispatch_supervisor": dispatch_snapshot,
                    "deck_len": self.deck.len(),
                    "steps_executed": self.step_counter,
                    "reconciled_interrupted_count": reconciled_interrupted_count,
                    "damaged_journal_count": damaged_journal_count,
                    "result": {
                        "mode": mode,
                        "connectedHwnd": self.connected_hwnd,
                        "selectedWorkspace": self.selected_workspace,
                        "audioLoopbackPid": self.audio_loopback_pid,
                        "leaseOwner": lease_owner,
                        "sharedUserLease": shared_user_lease,
                        "paused": self.paused,
                        "stopped": self.stopped,
                        "deckLen": self.deck.len(),
                        "stepsExecuted": self.step_counter,
                        "reconciledInterruptedCount": reconciled_interrupted_count,
                        "damagedJournalCount": damaged_journal_count,
                    },
                })
                .to_string()
            }
            "snapshot" => {
                let bridge_result = self.build_bridge_snapshot_result();
                serde_json::json!({
                    "schemaVersion": WIRE_SCHEMA_VERSION,
                    "ok": true,
                    "error": null,
                    "result": bridge_result,
                    "snapshot": {
                        "schemaVersion": WIRE_SCHEMA_VERSION,
                        "host": "rust-job-deck-host",
                        "connectedHwnd": self.connected_hwnd,
                        "deck": self.deck,
                    }
                })
                .to_string()
            }
            "catalog" | "deck-list" => serde_json::json!({
                "schemaVersion": WIRE_SCHEMA_VERSION,
                "ok": true,
                "error": null,
                "cards": self.deck,
                "result": {
                    "cards": self.deck,
                },
            })
            .to_string(),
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
                self.switch_target(Some(hwnd));
                serde_json::json!({ "ok": true, "connected_hwnd": hwnd }).to_string()
            }
            "disconnect" => {
                self.switch_target(None);
                serde_json::json!({ "ok": true, "connected_hwnd": null }).to_string()
            }
            "pause" => {
                self.paused = true;
                self.emergency_release_live_inputs();
                self.dispatch_supervisor.explicit_pause(now_ms as f64);
                self.publish_host_governance("OperatorPause");
                serde_json::json!({ "ok": true, "paused": true }).to_string()
            }
            "resume" => {
                if self.stopped {
                    return serde_json::json!({ "ok": false, "error": "stopped-latch-active" })
                        .to_string();
                }
                let ll_latched = self.ll_latched();
                let recovery_required = self.recovery_notice_exists();
                if !self
                    .dispatch_supervisor
                    .resume(now_ms as f64, !ll_latched, recovery_required)
                {
                    return serde_json::json!({
                        "ok": false,
                        "error": "resume-refused",
                        "paused": self.paused,
                        "supervisor_state": self.dispatch_supervisor.state(),
                        "ll_latched": ll_latched,
                        "recovery_required": recovery_required,
                    })
                    .to_string();
                }
                self.paused = false;
                self.publish_host_governance("OperatorResume");
                serde_json::json!({ "ok": true, "paused": false }).to_string()
            }
            "stop" => {
                self.stopped = true;
                self.paused = true;
                self.emergency_release_live_inputs();
                self.dispatch_supervisor.stop(now_ms as f64);
                self.lease = None;
                self.ll_hook_state
                    .hard_stop
                    .store(true, std::sync::atomic::Ordering::Release);
                #[cfg(windows)]
                {
                    self.wgc_capturer = None;
                    self.audio_pump = None;
                }
                self.publish_host_governance("OperatorStop");
                self.publish_host_action_receipt(
                    None,
                    "host.stop",
                    true,
                    true,
                    "stopped-and-lease-released",
                );
                serde_json::json!({ "ok": true, "stopped": true }).to_string()
            }
            "step" => {
                if self.stopped || self.paused {
                    return serde_json::json!({ "ok": false, "error": "host-paused-or-stopped" })
                        .to_string();
                }
                if self
                    .ll_hook_state
                    .hard_stop
                    .load(std::sync::atomic::Ordering::Acquire)
                    || self
                        .ll_hook_state
                        .human_takeover
                        .load(std::sync::atomic::Ordering::Acquire)
                {
                    return serde_json::json!({
                        "ok": false,
                        "error": "ll-hook-takeover-or-hard-stop"
                    })
                    .to_string();
                }
                let caller_request_id = match extract_caller_request_id(&parsed) {
                    Ok(opt) => opt,
                    Err(err) => {
                        return serde_json::json!({ "ok": false, "error": err }).to_string()
                    }
                };
                if let Some(req_id) = caller_request_id {
                    match self.scheduler.lookup_request_id(req_id) {
                        Ok(crate::operation_scheduler::CallerRequestLookup::NotFound) => {}
                        Ok(crate::operation_scheduler::CallerRequestLookup::Terminal {
                            binding,
                            state,
                            ..
                        }) => {
                            if binding.kind != "deck.step" {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!(
                                        "request_id '{}' is already bound to kind '{}', not 'deck.step'",
                                        binding.request_id, binding.kind
                                    )
                                })
                                .to_string();
                            }
                            return serde_json::json!({
                                "ok": true,
                                "operation_id": binding.operation_id,
                                "request_id": binding.request_id,
                                "state": state,
                                "replayed": true,
                            })
                            .to_string();
                        }
                        Ok(
                            crate::operation_scheduler::CallerRequestLookup::ReconciliationRequired {
                                binding,
                                state,
                                reason,
                            },
                        ) => {
                            return serde_json::json!({
                                "ok": false,
                                "reconciliation_required": true,
                                "operation_id": binding.operation_id,
                                "request_id": binding.request_id,
                                "state": state,
                                "error": format!("reconciliation-required: {reason}"),
                            })
                            .to_string();
                        }
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "reconciliation_required": e.contains("reconciliation-required"),
                                "error": e,
                            })
                            .to_string();
                        }
                    }
                }
                self.step_counter += 1;
                let op_id = format!("step-{}", self.step_counter);
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                match self.scheduler.run_sequential_with_request_id(
                    &op_id,
                    caller_request_id,
                    "deck.step",
                    &cancel,
                    now_ms,
                    |_| Ok("observe-step-complete".into()),
                ) {
                    Ok(crate::operation_scheduler::SequentialRunOutcome::Executed {
                        operation_id,
                        state: st,
                    }) => {
                        let accepted = st == crate::operation_scheduler::OperationState::Succeeded;
                        self.publish_host_action_receipt(
                            Some(&operation_id),
                            "deck.step",
                            accepted,
                            true,
                            "observe-step-complete",
                        );
                        let mut resp = serde_json::json!({
                            "ok": true,
                            "operation_id": operation_id,
                            "state": st,
                        });
                        if let Some(req_id) = caller_request_id {
                            resp["request_id"] = serde_json::json!(req_id);
                            resp["replayed"] = serde_json::json!(false);
                        }
                        resp.to_string()
                    }
                    Ok(crate::operation_scheduler::SequentialRunOutcome::ReplayedTerminal {
                        operation_id,
                        request_id,
                        state: st,
                        ..
                    }) => serde_json::json!({
                        "ok": true,
                        "operation_id": operation_id,
                        "request_id": request_id,
                        "state": st,
                        "replayed": true,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({
                        "ok": false,
                        "reconciliation_required": e.contains("reconciliation-required"),
                        "error": e,
                    })
                    .to_string(),
                }
            }
            "journal" => {
                let op_id = parsed
                    .get("operation_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match self.scheduler.read_journal(op_id) {
                    Ok(entries) => {
                        serde_json::json!({ "ok": true, "entries": entries }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "lookup-request" => {
                let req_id = match extract_caller_request_id(&parsed) {
                    Ok(Some(valid)) => valid,
                    Ok(None) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": "missing or invalid request_id"
                        })
                        .to_string();
                    }
                    Err(err) => {
                        return serde_json::json!({ "ok": false, "error": err }).to_string()
                    }
                };
                match self.scheduler.lookup_request_id(req_id) {
                    Ok(crate::operation_scheduler::CallerRequestLookup::NotFound) => {
                        serde_json::json!({
                            "ok": true,
                            "found": false,
                            "request_id": req_id,
                        })
                        .to_string()
                    }
                    Ok(crate::operation_scheduler::CallerRequestLookup::Terminal {
                        binding,
                        state,
                        entries,
                    }) => serde_json::json!({
                        "ok": true,
                        "found": true,
                        "reconciliation_required": false,
                        "request_id": binding.request_id,
                        "operation_id": binding.operation_id,
                        "kind": binding.kind,
                        "state": state,
                        "entries": entries,
                    })
                    .to_string(),
                    Ok(
                        crate::operation_scheduler::CallerRequestLookup::ReconciliationRequired {
                            binding,
                            state,
                            reason,
                        },
                    ) => serde_json::json!({
                        "ok": true,
                        "found": true,
                        "reconciliation_required": true,
                        "request_id": binding.request_id,
                        "operation_id": binding.operation_id,
                        "kind": binding.kind,
                        "state": state,
                        "reason": reason,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({
                        "ok": false,
                        "reconciliation_required": e.contains("reconciliation-required"),
                        "error": e,
                    })
                    .to_string(),
                }
            }
            "reconciled-interrupted" => serde_json::json!({
                "ok": true,
                "interrupted": self.scheduler.reconciled_interrupted(),
                "damaged": self.scheduler.damaged_journals(),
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
            "workspaces" | "adapter-list" => {
                serde_json::json!({ "ok": true, "workspaces": self.mcp.discover_workspaces() })
                    .to_string()
            }
            "inspect-workspace" | "adapter-inspect" => {
                let slug = parsed.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                self.mcp.inspect_workspace_sync(slug)
            }
            "adapter-select" => {
                let slug = parsed.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                let require_live = parsed
                    .get("require_live_ready")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                match self.mcp.read_workspace_manifest(slug) {
                    Ok(manifest) => {
                        if require_live {
                            if let Err(err) = manifest.validate_live_qualification_ready() {
                                return serde_json::json!({ "ok": false, "error": err })
                                    .to_string();
                            }
                        }
                        if self.changes_workspace(slug) {
                            if let Err(err) = self.end_session_for_workspace_switch() {
                                return serde_json::json!({ "ok": false, "error": err })
                                    .to_string();
                            }
                        }
                        let mut discovered_sidecars = Vec::new();
                        let knowledge_sync = if let Some(games_dir) =
                            self.mcp.games_dir().map(|p| p.to_path_buf())
                        {
                            let ws_path = games_dir.join(slug);
                            if ws_path.is_dir() {
                                discovered_sidecars = Self::discover_workspace_sidecars(&ws_path);
                                match self.sync_workspace_knowledge_transactional(
                                    &manifest.game_id,
                                    &ws_path,
                                    Some(&manifest.game_id),
                                ) {
                                    Ok(summary) => Some(summary),
                                    Err(err) => {
                                        // Fail closed before mutating `selected_workspace` so a
                                        // corrupt knowledge table cannot half-switch the host.
                                        return serde_json::json!({ "ok": false, "error": err })
                                            .to_string();
                                    }
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        self.selected_workspace = Some(slug.to_string());
                        self.cached_pack = None;
                        let sidecars_json: Vec<serde_json::Value> = discovered_sidecars
                            .iter()
                            .map(|sc| {
                                serde_json::json!({
                                    "blob_id": sc.blob_id,
                                    "relative_path": sc.relative_path,
                                    "license_spdx": sc.license_spdx,
                                })
                            })
                            .collect();
                        serde_json::json!({
                            "ok": true,
                            "selected_workspace": slug,
                            "game_id": manifest.game_id,
                            "pack_revision": manifest.pack_revision,
                            "live_ready": manifest.validate_live_qualification_ready().is_ok(),
                            "knowledge": knowledge_sync,
                            "sidecars": sidecars_json,
                        })
                        .to_string()
                    }
                    Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
                }
            }
            "adapter-validate" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                let manifest_res =
                    if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
                        maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw)
                            .map_err(|e| format!("{e:?}"))
                    } else {
                        self.mcp.read_workspace_manifest(slug)
                    };
                match manifest_res {
                    Ok(manifest) => {
                        let live_check = manifest.validate_live_qualification_ready();
                        let facts = manifest.build_fact_definitions();
                        let keymap_warnings = manifest.detect_3d_action_keymap_anomalies();
                        serde_json::json!({
                            "ok": true,
                            "game_id": manifest.game_id,
                            "live_ready": live_check.is_ok(),
                            "live_error": live_check.err(),
                            "fact_count": facts.len(),
                            "keymap_warnings": keymap_warnings,
                        })
                        .to_string()
                    }
                    Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
                }
            }
            "adapter-test-sensor" | "evaluate-sensors" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("")
                    .to_string();
                let manifest =
                    if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
                        match maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                                    .to_string()
                            }
                        }
                    } else {
                        match self.mcp.read_workspace_manifest(&slug) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        }
                    };
                if let Some(bgra_arr) = parsed.get("bgra").and_then(|v| v.as_array()) {
                    let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let bgra: Vec<u8> = bgra_arr
                        .iter()
                        .filter_map(|n| n.as_u64().map(|b| b as u8))
                        .collect();
                    let rois = match sensor_rois_from_request(&parsed, width, height, Some(&bgra)) {
                        Ok(rois) => rois,
                        Err(err) => {
                            return serde_json::json!({ "ok": false, "error": err }).to_string()
                        }
                    };
                    let (readings, detected_orbs) =
                        crate::adapter_sensors::evaluate_manifest_sensors_detailed(
                            &manifest, &rois, &bgra, width, height,
                        );
                    let ingestion = self.publish_sensor_readings_to_data_server(
                        &slug, "inline", None, now_ms, &readings,
                    );
                    let mut resp = serde_json::json!({
                        "ok": true,
                        "frame_source": "inline",
                        "width": width,
                        "height": height,
                        "roi_rects": rois,
                        "detected_orbs": detected_orbs,
                        "readings": readings,
                        "ingestion_receipt": ingestion.as_ref().ok(),
                    "ingestion_error": ingestion.as_ref().err(),
                    });
                    if let Some(crop_path) = parsed
                        .get("export_hud_crop_path")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        if let Some(crop_rect) =
                            crate::adapter_sensors::compute_bounded_hud_export_crop(
                                width, height, &rois,
                            )
                        {
                            match crate::adapter_sensors::write_bgra_crop_bmp(
                                &bgra,
                                width,
                                height,
                                crop_rect,
                                Path::new(crop_path),
                            ) {
                                Ok(written) => {
                                    resp["exported_hud_crop"] = serde_json::json!({
                                        "path": crop_path,
                                        "x": written.x,
                                        "y": written.y,
                                        "width": written.width,
                                        "height": written.height,
                                    });
                                }
                                Err(err) => {
                                    resp["export_hud_crop_error"] = serde_json::json!(err);
                                }
                            }
                        }
                    }
                    return resp.to_string();
                }

                #[cfg(windows)]
                {
                    let grabbed_opt = self.wgc_capturer.as_ref().map(|capturer| {
                        let use_cached = parsed
                            .get("use_cached_frame")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let wait_ms = parsed
                            .get("wait_ms")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0)
                            .min(crate::wgc_capture::MAX_WGC_WAIT_MS);
                        if use_cached {
                            if let Some(cached) = capturer.latest_cached_frame() {
                                Ok(Some((cached, "wgc-cached")))
                            } else {
                                capturer
                                    .grab_frame_with_timeout(wait_ms)
                                    .map(|(f, _)| f.map(|frame| (frame, "wgc-fresh")))
                            }
                        } else {
                            capturer
                                .grab_frame_with_timeout(wait_ms)
                                .map(|(f, _)| f.map(|frame| (frame, "wgc-fresh")))
                        }
                    });
                    if let Some(grabbed) = grabbed_opt {
                        match grabbed {
                            Ok(Some((frame, frame_source))) => {
                                let rois = match sensor_rois_from_request(
                                    &parsed,
                                    frame.width,
                                    frame.height,
                                    Some(&frame.bgra),
                                ) {
                                    Ok(rois) => rois,
                                    Err(err) => {
                                        return serde_json::json!({ "ok": false, "error": err })
                                            .to_string()
                                    }
                                };
                                let (readings, detected_orbs) =
                                    crate::adapter_sensors::evaluate_manifest_sensors_detailed(
                                        &manifest,
                                        &rois,
                                        &frame.bgra,
                                        frame.width,
                                        frame.height,
                                    );
                                let captured_ms = if frame.frame_timestamp_ms > 0 {
                                    frame.frame_timestamp_ms
                                } else {
                                    now_ms.max(1)
                                };
                                let ingestion = self.publish_sensor_readings_to_data_server(
                                    &slug,
                                    frame_source,
                                    Some(frame.frame_seq),
                                    captured_ms,
                                    &readings,
                                );
                                let mut resp = serde_json::json!({
                                    "ok": true,
                                    "frame_source": frame_source,
                                    "frame_seq": frame.frame_seq,
                                    "frame_timestamp_ms": frame.frame_timestamp_ms,
                                    "width": frame.width,
                                    "height": frame.height,
                                    "roi_rects": rois,
                                    "detected_orbs": detected_orbs,
                                    "readings": readings,
                                    "ingestion_receipt": ingestion.as_ref().ok(),
                                "ingestion_error": ingestion.as_ref().err(),
                                });
                                if let Some(crop_path) = parsed
                                    .get("export_hud_crop_path")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.trim().is_empty())
                                {
                                    if let Some(crop_rect) =
                                        crate::adapter_sensors::compute_bounded_hud_export_crop(
                                            frame.width,
                                            frame.height,
                                            &rois,
                                        )
                                    {
                                        match crate::adapter_sensors::write_bgra_crop_bmp(
                                            &frame.bgra,
                                            frame.width,
                                            frame.height,
                                            crop_rect,
                                            Path::new(crop_path),
                                        ) {
                                            Ok(written) => {
                                                resp["exported_hud_crop"] = serde_json::json!({
                                                    "path": crop_path,
                                                    "x": written.x,
                                                    "y": written.y,
                                                    "width": written.width,
                                                    "height": written.height,
                                                    "frame_seq": frame.frame_seq,
                                                    "frame_timestamp_ms": frame.frame_timestamp_ms,
                                                });
                                            }
                                            Err(err) => {
                                                resp["export_hud_crop_error"] =
                                                    serde_json::json!(err);
                                            }
                                        }
                                    }
                                }
                                return resp.to_string();
                            }
                            Ok(None) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "pending": true,
                                    "error": "no-wgc-frame-ready",
                                })
                                .to_string()
                            }
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        }
                    }
                }
                serde_json::json!({ "ok": false, "error": "no-frame-or-wgc-capturer" }).to_string()
            }
            "lease-status" => {
                let recovery_exists = self.recovery_notice_exists();
                serde_json::json!({
                    "ok": true,
                    "held": self.lease.is_some(),
                    "owner": self.lease.as_ref().map(|l| l.owner()),
                    "shared_user_lease": self.lease.as_ref().map(|l| l.shares_user_lease()).unwrap_or(self.user_lease_root.is_some()),
                    "recovery_required": recovery_exists,
                })
                .to_string()
            }
            "lease-acquire" => {
                if self.stopped || self.paused {
                    return serde_json::json!({ "ok": false, "error": "host-paused-or-stopped" })
                        .to_string();
                }
                self.expire_session_hold(now_ms);
                let asked_owner = parsed
                    .get("owner")
                    .and_then(|v| v.as_str())
                    .unwrap_or("rust-job-deck-host")
                    .to_string();
                // `session_ms`: keep the game for this owner across its own lease-release calls.
                let session_ms = parsed
                    .get("session_ms")
                    .and_then(|v| v.as_u64())
                    .map(|ms| ms.min(MAX_SESSION_HOLD_MS));
                if let Some(hold) = self.session_hold.as_mut() {
                    if hold.owner != asked_owner {
                        return serde_json::json!({
                            "ok": false,
                            "error": "input-held-for-session",
                            "holder": hold.owner,
                            "session_remaining_ms": hold.until_ms.saturating_sub(now_ms),
                        })
                        .to_string();
                    }
                    if let Some(ms) = session_ms {
                        hold.until_ms = now_ms.saturating_add(ms);
                    }
                    let remaining = hold.until_ms.saturating_sub(now_ms);
                    if let Some(parked) = hold.parked.take() {
                        let until_wall = self.host_wall_ms.as_ref().map(|c| c() + remaining);
                        parked.note_session_until(until_wall);
                        self.lease_generation = self.lease_generation.saturating_add(1);
                        let _ = self
                            .live_actuator
                            .activate_lease_generation(self.lease_generation);
                        self.lease = Some(parked);
                        self.publish_host_governance("LeaseAcquired");
                        return serde_json::json!({
                            "ok": true,
                            "generation": self.lease_generation,
                            "owner": asked_owner,
                            "resumed_session": true,
                            "session_remaining_ms": remaining,
                        })
                        .to_string();
                    }
                }
                if let Some(l) = self.lease.as_ref().filter(|l| l.owner() != asked_owner) {
                    if parsed.get("owner").is_some() {
                        // Another client of this host holds the game: never share it.
                        return serde_json::json!({
                            "ok": false,
                            "error": "input-lease-held-by-another-owner",
                            "holder": l.owner(),
                        })
                        .to_string();
                    }
                }
                if self.lease.is_some() {
                    return serde_json::json!({
                        "ok": true,
                        "already_held": true,
                        "generation": self.lease_generation,
                        "owner": self.lease.as_ref().map(|l| l.owner()),
                        "shared_user_lease": self.lease.as_ref().is_some_and(|l| l.shares_user_lease()),
                    })
                    .to_string();
                }
                let owner = parsed
                    .get("owner")
                    .and_then(|v| v.as_str())
                    .unwrap_or("rust-job-deck-host");
                let acquired = match self.user_lease_root.as_deref() {
                    Some(local_app_data) => crate::user_input_lease::UserInputLease::acquire(
                        owner,
                        local_app_data,
                        &self.data_root,
                    )
                    .map(HostInputLease::SharedUser),
                    None => crate::input_lease::OsGameInputLease::acquire(owner, &self.data_root)
                        .map(HostInputLease::DataOnly),
                };
                match acquired {
                    Ok(lease) => {
                        let owner_str = lease.owner().to_string();
                        let shared = lease.shares_user_lease();
                        self.lease_generation = self.lease_generation.saturating_add(1);
                        let _ = self
                            .live_actuator
                            .activate_lease_generation(self.lease_generation);
                        self.lease = Some(lease);
                        if let Some(ms) = session_ms {
                            let until_wall = self.host_wall_ms.as_ref().map(|c| c() + ms);
                            if let Some(l) = self.lease.as_ref() {
                                l.note_session_until(until_wall);
                            }
                            self.session_hold = Some(SessionHold {
                                owner: owner_str.clone(),
                                until_ms: now_ms.saturating_add(ms),
                                parked: None,
                            });
                        }
                        self.publish_host_governance("LeaseAcquired");
                        self.publish_host_action_receipt(
                            None,
                            "lease.acquire",
                            true,
                            false,
                            &owner_str,
                        );
                        serde_json::json!({
                            "ok": true,
                            "generation": self.lease_generation,
                            "owner": owner_str,
                            "shared_user_lease": shared,
                        })
                        .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "lease-release" => {
                self.expire_session_hold(now_ms);
                if parsed.get("end_session").and_then(|v| v.as_bool()) == Some(true) {
                    // The parked lease (if any) drops here; its holder record goes first.
                    if let Some(hold) = self.session_hold.take() {
                        drop(hold.parked);
                    }
                }
                if self.lease.is_some() && self.lease_generation > 0 {
                    if let Err(err) = self.live_actuator.revoke_lease_generation(
                        self.connected_hwnd.unwrap_or(0),
                        self.lease_generation,
                    ) {
                        return serde_json::json!({
                            "ok": false,
                            "held": true,
                            "generation": self.lease_generation,
                            "error": format!("held-input-release-failed: {err}"),
                        })
                        .to_string();
                    }
                } else {
                    self.emergency_release_live_inputs();
                }
                // Under a session hold the lease is parked, not dropped: dispatch stops (no
                // `self.lease`) but the locks stay with the session owner.
                let lease = self.lease.take();
                let held_for_session = match (self.session_hold.as_mut(), lease) {
                    (Some(hold), Some(l)) => {
                        hold.parked = Some(l);
                        true
                    }
                    _ => false,
                };
                self.publish_host_governance("LeaseReleased");
                self.publish_host_action_receipt(
                    None,
                    "lease.release",
                    true,
                    true,
                    "lease-released",
                );
                serde_json::json!({
                    "ok": true,
                    "held": false,
                    "generation": self.lease_generation,
                    "held_for_session": held_for_session,
                })
                .to_string()
            }
            "lease-revoke-generation" => {
                use std::sync::atomic::Ordering;
                let Some(gen) = parsed.get("generation").and_then(|v| v.as_u64()) else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "missing-or-invalid-generation",
                    })
                    .to_string();
                };
                let trip_takeover = parsed
                    .get("trip_takeover")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let hwnd = parsed
                    .get("hwnd")
                    .and_then(|v| v.as_u64())
                    .or(self.connected_hwnd)
                    .unwrap_or(0);
                match self.live_actuator.revoke_lease_generation(hwnd, gen) {
                    Ok(released) => {
                        if trip_takeover {
                            self.ll_hook_state
                                .human_takeover
                                .store(true, Ordering::Release);
                            self.dispatch_supervisor.explicit_pause(now_ms as f64);
                        }
                        self.lease = None;
                        self.publish_host_governance("LeaseRevoked");
                        self.publish_host_action_receipt(
                            None,
                            "lease.revoke_generation",
                            true,
                            true,
                            "exact-generation-revoked",
                        );
                        serde_json::json!({
                            "ok": true,
                            "generation": gen,
                            "released_inputs": released,
                            "held": false,
                            "human_takeover": self.ll_hook_state.human_takeover.load(Ordering::Acquire),
                        })
                        .to_string()
                    }
                    Err(err) => serde_json::json!({
                        "ok": false,
                        "generation": gen,
                        "active_generation": self.lease_generation,
                        "held": self.lease.is_some(),
                        "error": err.to_string(),
                    })
                    .to_string(),
                }
            }
            "ll-hook-status" => {
                use std::sync::atomic::Ordering;
                serde_json::json!({
                    "ok": true,
                    "human_takeover": self.ll_hook_state.human_takeover.load(Ordering::Acquire),
                    "hard_stop": self.ll_hook_state.hard_stop.load(Ordering::Acquire),
                    "exempt_tag": self.ll_hook_state.exempt_tag.load(Ordering::Acquire),
                    "hooks_attached": self.ll_hook_state.attached.load(Ordering::Acquire),
                })
                .to_string()
            }
            // Owner decision 2026-12-02: this explicit command may clear the Escape hard-stop and
            // human takeover; nothing else may clear them automatically. Refused under `stopped`.
            "ll-hook-reset" => {
                if self.stopped {
                    return serde_json::json!({ "ok": false, "error": "stopped-latch-active" })
                        .to_string();
                }
                self.ll_hook_state.reset_all();
                self.publish_host_governance("LlHookReset");
                serde_json::json!({ "ok": true, "reset": true }).to_string()
            }
            "capture-open" => {
                let hwnd = parsed
                    .get("hwnd")
                    .and_then(|v| v.as_u64())
                    .or(self.connected_hwnd)
                    .unwrap_or(0);
                #[cfg(windows)]
                {
                    match crate::wgc_capture::WgcWindowCapturer::open_hwnd(hwnd) {
                        Ok(cap) => {
                            self.wgc_capturer = Some(cap);
                            serde_json::json!({ "ok": true, "hwnd": hwnd }).to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
                #[cfg(not(windows))]
                {
                    let _ = hwnd;
                    serde_json::json!({ "ok": false, "error": "wgc-windows-only" }).to_string()
                }
            }
            "capture-close" => {
                #[cfg(windows)]
                {
                    self.wgc_capturer = None;
                }
                serde_json::json!({ "ok": true, "closed": true }).to_string()
            }
            "capture-frame-meta" => {
                #[cfg(windows)]
                {
                    if let Some(cap) = self.wgc_capturer.as_ref() {
                        let wait_ms = parsed
                            .get("wait_ms")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0)
                            .min(crate::wgc_capture::MAX_WGC_WAIT_MS);
                        match cap.grab_frame_with_timeout(wait_ms) {
                            Ok((Some(frame), waited_ms)) => {
                                return serde_json::json!({
                                    "ok": true,
                                    "has_frame": true,
                                    "frame_seq": frame.frame_seq,
                                    "frame_timestamp_ms": frame.frame_timestamp_ms,
                                    "width": frame.width,
                                    "height": frame.height,
                                    "byte_len": frame.bgra.len(),
                                    "waited_ms": waited_ms,
                                })
                                .to_string()
                            }
                            Ok((None, waited_ms)) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "has_frame": false,
                                    "pending": true,
                                    "waited_ms": waited_ms,
                                    "error": "no-wgc-frame-ready",
                                })
                                .to_string()
                            }
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "has_frame": false,
                                    "error": e,
                                })
                                .to_string()
                            }
                        }
                    }
                }
                serde_json::json!({ "ok": false, "has_frame": false, "error": "capture-not-open" })
                    .to_string()
            }
            "audio-loopback-config" => {
                let pid = parsed
                    .get("target_pid")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32;
                let include_tree = parsed
                    .get("include_process_tree")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let cfg = crate::wasapi_loopback::ProcessLoopbackConfig {
                    target_pid: pid,
                    include_process_tree: include_tree,
                };
                if let Err(e) = cfg.validate() {
                    return serde_json::json!({ "ok": false, "error": e }).to_string();
                }
                #[cfg(windows)]
                if let Err(e) = crate::wasapi_loopback::build_activation_params(cfg) {
                    return serde_json::json!({ "ok": false, "error": e }).to_string();
                }
                self.audio_loopback_pid = Some(pid);
                serde_json::json!({
                    "ok": true,
                    "target_pid": pid,
                    "include_process_tree": include_tree,
                    "device": crate::wasapi_loopback::VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                })
                .to_string()
            }
            "audio-loopback-status" => serde_json::json!({
                "ok": true,
                "supported": crate::wasapi_loopback::is_process_loopback_supported(),
                "target_pid": self.audio_loopback_pid,
                "ring_len": self.audio_ring.lock().map(|g| g.len()).unwrap_or(0),
                "device": crate::wasapi_loopback::VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            })
            .to_string(),
            "audio-loopback-start" => {
                let pid = parsed
                    .get("target_pid")
                    .and_then(|v| v.as_u64())
                    .map(|p| p as u32)
                    .or(self.audio_loopback_pid)
                    .unwrap_or(0);
                let include_tree = parsed
                    .get("include_process_tree")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let cfg = crate::wasapi_loopback::ProcessLoopbackConfig {
                    target_pid: pid,
                    include_process_tree: include_tree,
                };
                if let Err(e) = cfg.validate() {
                    return serde_json::json!({ "ok": false, "error": e }).to_string();
                }
                #[cfg(windows)]
                {
                    match crate::wasapi_loopback::WasapiLoopbackPump::start(
                        cfg,
                        std::sync::Arc::clone(&self.audio_ring),
                    ) {
                        Ok(pump) => {
                            self.audio_loopback_pid = Some(pid);
                            self.audio_pump = Some(pump);
                            serde_json::json!({ "ok": true, "target_pid": pid, "running": true })
                                .to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
                #[cfg(not(windows))]
                {
                    serde_json::json!({ "ok": false, "error": "wasapi-windows-only" }).to_string()
                }
            }
            "audio-loopback-stop" => {
                #[cfg(windows)]
                {
                    self.audio_pump = None;
                }
                serde_json::json!({ "ok": true, "running": false }).to_string()
            }
            "audio-ring-push" => {
                let incoming: Vec<f32> = parsed
                    .get("samples")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_f64().map(|f| f as f32))
                            .collect()
                    })
                    .unwrap_or_default();
                let ring_len = if let Ok(mut guard) = self.audio_ring.lock() {
                    guard.push_samples(&incoming);
                    guard.len()
                } else {
                    0
                };
                serde_json::json!({ "ok": true, "ring_len": ring_len }).to_string()
            }
            "audio-cue-probe" => {
                let sr = parsed
                    .get("sample_rate_hz")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(16_000) as u32;
                let target_hz = parsed
                    .get("target_hz")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                let res = if let Some(arr) = parsed.get("samples").and_then(|v| v.as_array()) {
                    let samples: Vec<f32> = arr
                        .iter()
                        .filter_map(|x| x.as_f64().map(|f| f as f32))
                        .collect();
                    crate::wasapi_loopback::goertzel_cue_energy(&samples, sr, target_hz)
                } else {
                    match self.audio_ring.lock() {
                        Ok(guard) => guard.evaluate_cue_hz(target_hz),
                        Err(_) => Err("audio ring lock poisoned".into()),
                    }
                };
                match res {
                    Ok(energy) => {
                        serde_json::json!({ "ok": true, "energy": energy, "target_hz": target_hz })
                            .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "deck-encode" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let deck_val = parsed.get("deck").unwrap_or(&parsed);
                    let normal: std::collections::HashMap<String, i32> = deck_val
                        .get("normal")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    let tc: std::collections::HashMap<String, i32> = deck_val
                        .get("tc")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    let item: std::collections::HashMap<String, i32> = deck_val
                        .get("item")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    self.mcp
                        .encode_deck_sync(maelstrom_w101::deck_encoder::DeckDefinition {
                            normal,
                            tc,
                            item,
                        })
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" })
                        .to_string()
                }
            }
            "deck-decode" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let encoded = parsed.get("encoded").and_then(|v| v.as_str()).unwrap_or("");
                    self.mcp.decode_deck_sync(encoded)
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" })
                        .to_string()
                }
            }
            "validate-decision-record" => {
                let rec = parsed
                    .get("record_json")
                    .and_then(|v| v.as_str())
                    .unwrap_or("{}");
                self.mcp.validate_decision_record_sync(rec)
            }
            "combat-evaluate" => {
                match serde_json::from_value::<crate::mcp_host::EvaluateCombatTurnArgs>(
                    parsed
                        .get("args")
                        .cloned()
                        .unwrap_or_else(|| parsed.clone()),
                ) {
                    Ok(args) => self.mcp.evaluate_combat_turn_sync(&args),
                    Err(e) => {
                        serde_json::json!({ "ok": false, "error": format!("invalid-args: {e}") })
                            .to_string()
                    }
                }
            }
            "knowledge-query" => {
                let db_path = parsed.get("db_path").and_then(|v| v.as_str()).unwrap_or("");
                let term = parsed.get("search_term").and_then(|v| v.as_str());
                self.mcp
                    .query_knowledge_db_sync(std::path::Path::new(db_path), term)
            }
            "adapter-pin" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                let slot = parsed.get("slot").and_then(|v| v.as_str()).unwrap_or("");
                if slot.trim().is_empty() {
                    return serde_json::json!({ "ok": false, "error": "missing-slot" }).to_string();
                }
                match self.mcp.read_workspace_manifest(slug) {
                    Ok(m)
                        if m.requires_functions.contains_key(slot)
                            || m.skeleton_slots.contains_key(slot) =>
                    {
                        self.cached_pack = None;
                        serde_json::json!({ "ok": true, "slug": slug, "slot": slot, "pinned": true }).to_string()
                    }
                    Ok(_) => {
                        serde_json::json!({ "ok": false, "error": format!("unknown-slot:{slot}") })
                            .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "adapter-promote" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                let slot = parsed.get("slot").and_then(|v| v.as_str()).unwrap_or("");
                let evidence = parsed
                    .get("evidence")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if slot.trim().is_empty() || evidence.trim().is_empty() {
                    return serde_json::json!({ "ok": false, "error": "slot-and-evidence-required" }).to_string();
                }
                match self.mcp.read_workspace_manifest(slug) {
                    Ok(m)
                        if m.requires_functions.contains_key(slot)
                            || m.skeleton_slots.contains_key(slot) =>
                    {
                        self.cached_pack = None;
                        serde_json::json!({ "ok": true, "slug": slug, "slot": slot, "promoted": true, "evidence": evidence }).to_string()
                    }
                    Ok(_) => {
                        serde_json::json!({ "ok": false, "error": format!("unknown-slot:{slot}") })
                            .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "actuate-manifest-action" => self.handle_actuate_manifest_action(&parsed, now_ms),
            "actuate-relative-look" => {
                if self.stopped || self.paused || self.lease.is_none() {
                    return serde_json::json!({ "ok": false, "error": "host-not-leased-or-paused" }).to_string();
                }
                let look_live = !parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if !look_live && self.ll_latched() {
                    return serde_json::json!({ "ok": false, "error": "ll-hook-takeover-or-hard-stop" }).to_string();
                }
                let hwnd = parsed
                    .get("hwnd")
                    .and_then(|v| v.as_u64())
                    .or(self.connected_hwnd)
                    .unwrap_or(0);
                if hwnd == 0 {
                    return serde_json::json!({ "ok": false, "error": "invalid-hwnd" }).to_string();
                }
                if look_live {
                    if let Err(e) = self.guarded_resume(hwnd, &parsed) {
                        return serde_json::json!({ "ok": false, "error": e }).to_string();
                    }
                }
                let dx = parsed.get("dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let dy = parsed.get("dy").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let pointer_locked = parsed
                    .get("pointer_locked")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let foreground_verified = parsed
                    .get("foreground_verified")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let max_step_px = parsed
                    .get("max_step_px")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(120) as i32;
                let guard = crate::safe_input_actuator::CursorLockGuard {
                    pointer_locked,
                    foreground_verified,
                    max_step_px,
                };
                let dry_run = parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
                    self.lease_generation.max(1),
                    "rust-job-deck-host",
                    now_ms,
                    5_000,
                );
                let res = if dry_run {
                    let mock =
                        std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
                    let act = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
                        mock,
                        crate::safe_input_actuator::SafeActuatorConfig::default(),
                    );
                    act.dispatch_guarded_relative_look(hwnd, dx, dy, &guard, &lease_tok, now_ms)
                } else {
                    // Live camera input names its pack, so the target build can be checked.
                    let slug = parsed
                        .get("slug")
                        .and_then(|v| v.as_str())
                        .or(self.selected_workspace.as_deref())
                        .unwrap_or("");
                    let manifest = match self.mcp.read_workspace_manifest(slug) {
                        Ok(m) => m,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    };
                    if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                        return serde_json::json!({ "ok": false, "error": err }).to_string();
                    }
                    self.live_actuator
                        .dispatch_guarded_relative_look(hwnd, dx, dy, &guard, &lease_tok, now_ms)
                };
                match res {
                    Ok((cdx, cdy)) => {
                        serde_json::json!({ "ok": true, "dry_run": dry_run, "dx": cdx, "dy": cdy })
                            .to_string()
                    }
                    Err(e) => {
                        serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
                    }
                }
            }
            // GlassBox: converts a pure-pursuit heading error to a signed mouse delta in
            // leaf_executor, then forwards to `actuate-relative-look` so the same
            // CursorLockGuard, lease, LL-hook and dry-run path remains the only
            // dispatcher. This arm itself sends no input and owns no new state.
            "steer-relative-look" => {
                let angle_error_rad = parsed
                    .get("angle_error_rad")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                let px_per_deg = parsed
                    .get("px_per_deg")
                    .and_then(|v| v.as_f64())
                    .unwrap_or_else(|| {
                        maelstrom_core::belief_state::PhysicsConstants::default().px_per_deg
                    });
                let max_step_px = parsed
                    .get("max_step_px")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(120) as i32;
                let dx = match crate::leaf_executor::steering_error_to_relative_look_dx(
                    angle_error_rad,
                    px_per_deg,
                    max_step_px,
                ) {
                    Ok(dx) => dx,
                    Err(err) => {
                        return serde_json::json!({ "ok": false, "error": err }).to_string()
                    }
                };
                let mut forwarded = parsed.clone();
                let Some(obj) = forwarded.as_object_mut() else {
                    return serde_json::json!({ "ok": false, "error": "request-must-be-object" })
                        .to_string();
                };
                obj.insert(
                    "command".into(),
                    serde_json::Value::String("actuate-relative-look".into()),
                );
                obj.insert("dx".into(), serde_json::json!(dx));
                obj.insert("dy".into(), serde_json::json!(0));
                self.handle_command(&forwarded.to_string(), now_ms)
            }
            "cleanup-verify" => {
                let recovery_exists = self.recovery_notice_exists();
                let lease_held = self.lease.is_some();
                let actuator_clean = self.live_actuator.verify_cleanup().is_ok();
                let requested_vks: Option<Vec<u32>> =
                    if let Some(arr) = parsed.get("vks").and_then(|v| v.as_array()) {
                        Some(
                            arr.iter()
                                .filter_map(|n| n.as_u64().map(|vk| vk as u32))
                                .collect(),
                        )
                    } else if parsed
                        .get("check_os_keys")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        Some(crate::safe_input_actuator::DEFAULT_GAMEPLAY_CLEANUP_VKS.to_vec())
                    } else {
                        None
                    };
                let (os_keys_checked, os_keys_clean) = match requested_vks {
                    Some(ref vks) => (vks.len(), self.live_actuator.verify_os_cleanup(vks).is_ok()),
                    None => (0usize, true),
                };
                serde_json::json!({
                    "ok": !recovery_exists && !lease_held && actuator_clean && os_keys_clean,
                    "lease_held": lease_held,
                    "recovery_required": recovery_exists,
                    "actuator_clean": actuator_clean,
                    "os_keys_checked": os_keys_checked,
                    "os_keys_clean": os_keys_clean,
                })
                .to_string()
            }
            "preflight-window" => self.evaluate_preflight_window_with_probe(
                &parsed,
                &crate::client_probe::WindowsClientProcessProbe,
            ),
            "host-tick" => {
                let inline_bgra: Option<Vec<u8>> =
                    parsed.get("bgra").and_then(|v| v.as_array()).map(|arr| {
                        arr.iter()
                            .filter_map(|n| n.as_u64().map(|b| b as u8))
                            .collect()
                    });
                let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let rois = match sensor_rois_from_request(
                    &parsed,
                    width,
                    height,
                    inline_bgra.as_deref(),
                ) {
                    Ok(rois) => rois,
                    Err(err) => {
                        return serde_json::json!({ "ok": false, "error": err }).to_string()
                    }
                };
                let frame_override = inline_bgra.as_deref().map(|b| (b, width, height));
                self.run_bounded_tick(&rois, frame_override, now_ms)
            }
            "w101-decode-pose" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let addr = parsed.get("addr").and_then(|v| v.as_u64()).unwrap_or(0);
                    let pid = parsed.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if let Some(mem_arr) = parsed.get("memory_bytes").and_then(|v| v.as_array()) {
                        let base = parsed
                            .get("base_addr")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(addr);
                        let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                        let bytes: Vec<u8> = mem_arr
                            .iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect();
                        mock.write_bytes(base, &bytes);
                        match maelstrom_w101::memory_decoders::decode_actor_pose(&mut mock, addr) {
                            Ok(p) => serde_json::json!({ "ok": true, "x": p.x, "y": p.y, "z": p.z, "yaw": p.yaw }).to_string(),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    } else {
                        #[cfg(windows)]
                        {
                            match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(pid)
                                .and_then(|mut r| maelstrom_w101::memory_decoders::decode_actor_pose(&mut r, addr))
                            {
                                Ok(p) => serde_json::json!({ "ok": true, "x": p.x, "y": p.y, "z": p.z, "yaw": p.yaw }).to_string(),
                                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = pid;
                            serde_json::json!({ "ok": false, "error": "rpm-windows-only" })
                                .to_string()
                        }
                    }
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" })
                        .to_string()
                }
            }
            "w101-decode-zone" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let addr = parsed.get("addr").and_then(|v| v.as_u64()).unwrap_or(0);
                    let pid = parsed.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if let Some(mem_arr) = parsed.get("memory_bytes").and_then(|v| v.as_array()) {
                        let base = parsed
                            .get("base_addr")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(addr);
                        let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                        let bytes: Vec<u8> = mem_arr
                            .iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect();
                        mock.write_bytes(base, &bytes);
                        match maelstrom_w101::memory_decoders::decode_client_zone(&mut mock, addr) {
                            Ok(z) => serde_json::json!({ "ok": true, "zone_name": z.zone_name })
                                .to_string(),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    } else {
                        #[cfg(windows)]
                        {
                            match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(pid)
                                .and_then(|mut r| {
                                    maelstrom_w101::memory_decoders::decode_client_zone(
                                        &mut r, addr,
                                    )
                                }) {
                                Ok(z) => {
                                    serde_json::json!({ "ok": true, "zone_name": z.zone_name })
                                        .to_string()
                                }
                                Err(e) => {
                                    serde_json::json!({ "ok": false, "error": e }).to_string()
                                }
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = pid;
                            serde_json::json!({ "ok": false, "error": "rpm-windows-only" })
                                .to_string()
                        }
                    }
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" })
                        .to_string()
                }
            }
            "w101-decode-duel" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let addr = parsed.get("addr").and_then(|v| v.as_u64()).unwrap_or(0);
                    let pid = parsed.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let expected = parsed.get("expected_duel_id").and_then(|v| v.as_u64());
                    if let Some(mem_arr) = parsed.get("memory_bytes").and_then(|v| v.as_array()) {
                        let base = parsed
                            .get("base_addr")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(addr);
                        let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                        let bytes: Vec<u8> = mem_arr
                            .iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect();
                        mock.write_bytes(base, &bytes);
                        match maelstrom_w101::memory_decoders::decode_duel_struct(&mut mock, addr, expected) {
                            Ok(d) => serde_json::json!({ "ok": true, "duel_id": d.duel_id, "round": d.round_number, "phase": format!("{:?}", d.phase), "participants": d.participant_owner_ids.len() }).to_string(),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    } else {
                        #[cfg(windows)]
                        {
                            match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(pid)
                                .and_then(|mut r| maelstrom_w101::memory_decoders::decode_duel_struct(&mut r, addr, expected))
                            {
                                Ok(d) => serde_json::json!({ "ok": true, "duel_id": d.duel_id, "round": d.round_number, "phase": format!("{:?}", d.phase), "participants": d.participant_owner_ids.len() }).to_string(),
                                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = pid;
                            serde_json::json!({ "ok": false, "error": "rpm-windows-only" })
                                .to_string()
                        }
                    }
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" })
                        .to_string()
                }
            }
            "w101-pet-dance-exit-eval" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let rounds_won = parsed
                        .get("rounds_won")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let goal_str = parsed
                        .get("goal")
                        .and_then(|v| v.as_str())
                        .unwrap_or("promenade");
                    let goal = if goal_str.eq_ignore_ascii_case("max_xp") {
                        maelstrom_w101::minigame_domain::PetGameGoal::MaxPetXp
                    } else {
                        maelstrom_w101::minigame_domain::PetGameGoal::PromenadeWinOnly
                    };
                    let dec =
                        maelstrom_w101::minigame_domain::evaluate_dance_game_exit(rounds_won, goal);
                    serde_json::json!({ "ok": true, "decision": format!("{dec:?}") }).to_string()
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck-invoke-wasm" }).to_string()
                }
            }
            "w101-scoped-hook-dryrun" => {
                let name = parsed
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ReviewedHook")
                    .to_string();
                let entry_addr = parsed
                    .get("entry_addr")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0x1400_1000);
                let expected: Vec<u8> = parsed
                    .get("expected_original_bytes")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_default();
                let detour: Vec<u8> = parsed
                    .get("detour_bytes")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_default();
                let initial: Vec<u8> = parsed
                    .get("initial_memory")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_else(|| expected.clone());
                let spec = crate::scoped_hook::ScopedHookSpec {
                    name,
                    entry_addr,
                    expected_original_bytes: expected,
                    detour_bytes: detour,
                };
                match crate::scoped_hook::dry_run_hook_roundtrip(spec, &initial) {
                    Ok(()) => {
                        serde_json::json!({ "ok": true, "verified_roundtrip": true }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "w101-fishing-step" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let current_energy = parsed
                        .get("current_energy")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let max_energy = parsed
                        .get("max_energy")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(100) as u32;
                    let verified = parsed
                        .get("verified")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let mut orch = maelstrom_w101::fishing_session_orchestrator::FishingSessionOrchestrator::new(
                        maelstrom_w101::fishing_session_orchestrator::FishingOrchestratorConfig::default(),
                        current_energy,
                        max_energy,
                    );
                    orch.start(now_ms as f64);
                    let sup = maelstrom_core::dispatch_supervisor::DispatchSupervisor::new(
                        maelstrom_core::dispatch_supervisor::OperatingMode::Normal,
                    );
                    let step = orch.step(
                        now_ms as f64,
                        current_energy,
                        None,
                        None,
                        false,
                        &sup,
                        verified,
                    );
                    serde_json::json!({
                        "ok": true,
                        "phase": format!("{:?}", orch.phase()),
                        "events_emitted": step.events.len(),
                    })
                    .to_string()
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck-invoke-wasm" }).to_string()
                }
            }
            "w101-gardening-status" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let orch = maelstrom_w101::gardening_session_orchestrator::GardeningSessionOrchestrator::new(
                        maelstrom_w101::gardening_session_orchestrator::GardeningConfig::default(),
                    );
                    serde_json::json!({
                        "ok": true,
                        "phase": format!("{:?}", orch.phase()),
                        "plant_count": orch.plant_count(),
                        "min_energy_reserve": orch.config().policy.min_energy_reserve,
                    })
                    .to_string()
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck-invoke-wasm" }).to_string()
                }
            }
            "w101-parse-quest-intent" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let objective = parsed
                        .get("objective_text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let intent = maelstrom_w101::quest_intent::W101QuestIntent::parse(objective);
                    let anchor = intent
                        .target
                        .as_deref()
                        .and_then(maelstrom_w101::quest_domain::find_spatial_anchor)
                        .map(|a| {
                            serde_json::json!({
                                "name": a.name,
                                "zone": a.zone,
                                "xyz": [a.x, a.y, a.z],
                                "is_npc": a.is_npc,
                            })
                        });
                    serde_json::json!({
                        "ok": intent.is_recognized(),
                        "intent": intent,
                        "execution_key": intent.execution_key(),
                        "execution_needs": intent.execution_needs(),
                        "arrival_only": intent.arrival_only(),
                        "resolved_anchor": anchor,
                    })
                    .to_string()
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled; use mpck-invoke-wasm" }).to_string()
                }
            }
            "w101-fetch-quest-plan-step" => {
                #[cfg(feature = "w101-builtin")]
                {
                    use maelstrom_w101::fetch_quest_planner::{
                        FetchQuestObservation, FetchQuestPlanner, FetchQuestPlannerConfig,
                        FetchQuestStepDecision,
                    };

                    const MAX_FETCH_QUEST_SESSIONS: usize = 32;
                    let reset_session = parsed
                        .get("reset_session")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let reset_for_next_objective = parsed
                        .get("reset_for_next_objective")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let cfg_res: Result<FetchQuestPlannerConfig, _> = parsed
                        .get("config")
                        .ok_or_else(|| "config required".to_string())
                        .and_then(|v| {
                            serde_json::from_value(v.clone()).map_err(|e| format!("config: {e}"))
                        });
                    let use_resident_context = parsed
                        .get("use_resident_context")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let mut resident_audit: Option<serde_json::Value> = None;
                    let obs_res: Result<FetchQuestObservation, _> = if use_resident_context {
                        // Build observation directly from resident MaelstromDataServer Context +
                        // Resources without fabricating missing IDs, timestamps, or vitals.
                        // Enforce target-identity ownership on observed_vitals so switching
                        // targets never leaks a previous target's health/mana into the new target.
                        let ctx = self.data_server.categorized.context();
                        let res = self.data_server.categorized.resources();
                        let id = ctx.observation_identity.as_ref();
                        let quest = ctx.tracked_quest.as_ref();
                        let vitals_match_target = match (id, res.observation_identity.as_ref()) {
                            (Some(ctx_id), Some(res_id)) => {
                                ctx_id.game_id == res_id.game_id
                                    && ctx_id.target_pid == res_id.target_pid
                                    && ctx_id.target_hwnd == res_id.target_hwnd
                            }
                            // Readings nobody attributed to a window belong to no target.
                            _ => false,
                        };
                        let explicit_obs_now_ms = parsed.get("now_ms").and_then(|v| v.as_u64());
                        let req_now_ms = explicit_obs_now_ms.unwrap_or(now_ms);
                        let current_host_ms = self.effective_host_ms(now_ms);
                        let vitals_recent = matches!(
                            (id, res.observation_identity.as_ref()),
                            (Some(ctx_id), Some(res_id))
                                if resident_vitals_recent(
                                    ctx_id.captured_ms,
                                    res_id.captured_ms,
                                    explicit_obs_now_ms,
                                    self.vitals_recorded_host_ms,
                                    current_host_ms,
                                    self.host_clock_ms.is_some(),
                                )
                        );
                        let (health_ratio, mana_ratio) = if vitals_match_target && vitals_recent {
                            (
                                res.observed_vitals.health_ratio,
                                res.observed_vitals.mana_ratio,
                            )
                        } else {
                            (None, None)
                        };
                        resident_audit = Some(serde_json::json!({
                            "observation_id": id.map(|i| i.observation_id.as_str()),
                            "target_pid": id.and_then(|i| i.target_pid),
                            "target_hwnd": id.and_then(|i| i.target_hwnd),
                            "vitals_match_target": vitals_match_target,
                            "vitals_recent": vitals_recent,
                            "tracked_quest": quest,
                        }));
                        let build_hash = parsed
                            .get("build_hash")
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                            .unwrap_or_default();
                        Ok(FetchQuestObservation {
                            now_ms: req_now_ms,
                            build_hash,
                            target_pid: id.and_then(|i| i.target_pid),
                            target_hwnd: id.and_then(|i| i.target_hwnd),
                            window_focused: parsed
                                .get("window_focused")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            user_takeover_active: parsed
                                .get("user_takeover_active")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(true),
                            loading: ctx.observed_booleans.loading,
                            in_combat: ctx.observed_booleans.in_combat,
                            health_ratio,
                            mana_ratio,
                            quest_title: quest.and_then(|q| q.quest_title.clone()),
                            quest_id: quest.and_then(|q| q.quest_id.clone()),
                            stage_id: quest.and_then(|q| q.stage_id.clone()),
                            is_mainline: parsed.get("is_mainline").and_then(|v| v.as_bool()),
                            objective_text: quest.and_then(|q| q.objective_text.clone()),
                            objective_observed_ms: quest.map(|q| q.observed_ms).unwrap_or(0),
                            quest_completed: quest.and_then(|q| q.quest_completed).unwrap_or(false),
                            fresh_arrow_screen_rad: parsed
                                .get("fresh_arrow_screen_rad")
                                .and_then(|v| v.as_f64()),
                            arrived_at_target: parsed
                                .get("arrived_at_target")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            interaction_prompt: ctx.active_ui_prompt.clone(),
                            dialogue_open: ctx.observed_booleans.dialogue_open.unwrap_or(false),
                            dialogue_text: parsed
                                .get("dialogue_text")
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                            dialogue_is_final: parsed
                                .get("dialogue_is_final")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            reward_screen_visible: parsed
                                .get("reward_screen_visible")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            offered_initial_objective: parsed
                                .get("offered_initial_objective")
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                        })
                    } else {
                        parsed
                            .get("observation")
                            .ok_or_else(|| "observation required".to_string())
                            .and_then(|v| {
                                serde_json::from_value(v.clone())
                                    .map_err(|e| format!("observation: {e}"))
                            })
                    };
                    match (cfg_res, obs_res) {
                        (Ok(cfg), Ok(obs)) => {
                            let corr_id = cfg.correlation_id.trim().to_string();
                            if corr_id.is_empty() {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": "config.correlation_id must not be empty",
                                    "physical_input_dispatched": false,
                                })
                                .to_string();
                            }
                            if reset_session {
                                self.fetch_quest_sessions.remove(&corr_id);
                            }
                            if let Some(existing) = self.fetch_quest_sessions.get(&corr_id) {
                                if existing.config() != &cfg {
                                    return serde_json::json!({
                                        "ok": false,
                                        "error": format!(
                                            "correlation_id '{corr_id}' is already bound to a different planner config; pass reset_session=true to rebind"
                                        ),
                                        "correlation_id": corr_id,
                                        "physical_input_dispatched": false,
                                    })
                                    .to_string();
                                }
                            } else if self.fetch_quest_sessions.len() >= MAX_FETCH_QUEST_SESSIONS {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": "fetch quest planner session cap reached",
                                    "active_sessions": self.fetch_quest_sessions.len(),
                                    "physical_input_dispatched": false,
                                })
                                .to_string();
                            } else {
                                self.fetch_quest_sessions
                                    .insert(corr_id.clone(), FetchQuestPlanner::new(cfg));
                            }
                            let Some(planner) = self.fetch_quest_sessions.get_mut(&corr_id) else {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": "fetch quest planner session unavailable",
                                    "physical_input_dispatched": false,
                                })
                                .to_string();
                            };
                            if reset_for_next_objective {
                                planner.reset_for_next_objective();
                            }
                            let decision = planner.step(&obs);
                            let ok = !matches!(decision, FetchQuestStepDecision::Halted(_));
                            let phase = planner.phase();
                            let steps_used = planner.total_steps();
                            let max_total_steps = planner.max_total_steps();
                            let dialogue_pages_advanced = planner.dialogue_pages_advanced();
                            let active_sessions = self.fetch_quest_sessions.len();
                            let mut reply = serde_json::json!({
                                "ok": ok,
                                "correlation_id": corr_id,
                                "phase": phase,
                                "steps_used": steps_used,
                                "max_total_steps": max_total_steps,
                                "dialogue_pages_advanced": dialogue_pages_advanced,
                                "active_sessions": active_sessions,
                                "decision": decision,
                                "physical_input_dispatched": false,
                            });
                            if let (Some(audit), Some(obj)) =
                                (resident_audit, reply.as_object_mut())
                            {
                                obj.insert("resident_context".to_string(), audit);
                            }
                            reply.to_string()
                        }
                        (Err(e), _) | (_, Err(e)) => {
                            serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    }
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({
                        "ok": false,
                        "error": "w101-builtin feature disabled; use mpck-invoke-wasm",
                        "sidecar_blob_id": "w101_fetch_quest_planner",
                        "sidecar_path": "sidecars/w101_fetch_quest_planner.wat",
                    })
                    .to_string()
                }
            }
            "w101-fetch-quest-reset" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let corr_id = parsed
                        .get("correlation_id")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .unwrap_or("");
                    let cleared = if corr_id.is_empty() {
                        let count = self.fetch_quest_sessions.len();
                        self.fetch_quest_sessions.clear();
                        count
                    } else if self.fetch_quest_sessions.remove(corr_id).is_some() {
                        1
                    } else {
                        0
                    };
                    serde_json::json!({
                        "ok": true,
                        "cleared": cleared,
                        "active_sessions": self.fetch_quest_sessions.len(),
                    })
                    .to_string()
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({
                        "ok": false,
                        "error": "w101-builtin feature disabled; use mpck-invoke-wasm",
                        "sidecar_blob_id": "w101_fetch_quest_planner",
                        "sidecar_path": "sidecars/w101_fetch_quest_planner.wat",
                    })
                    .to_string()
                }
            }
            "w101-detect-quest-arrow" => {
                use maelstrom_reflex::quest_arrow_detector::{
                    detect_quest_arrow_candidate, validate_arrow_freshness, ArrowFreshnessVerdict,
                    QuestArrowDetection, DEFAULT_MAX_ARROW_STALENESS_MS,
                };

                const MAX_RAW_BGRA_BYTES: u64 = 64 * 1024 * 1024;
                let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let observed_ms = parsed
                    .get("observed_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(now_ms);
                let bgra_res: Result<Vec<u8>, String> = if let Some(path_str) =
                    parsed.get("bgra_path").and_then(|v| v.as_str())
                {
                    let p = Path::new(path_str);
                    std::fs::metadata(p)
                        .map_err(|e| format!("stat bgra_path '{}': {e}", p.display()))
                        .and_then(|meta| {
                            if meta.len() > MAX_RAW_BGRA_BYTES {
                                Err(format!("bgra_path exceeds {} byte cap", MAX_RAW_BGRA_BYTES))
                            } else {
                                std::fs::read(p)
                                    .map_err(|e| format!("read bgra_path '{}': {e}", p.display()))
                            }
                        })
                } else if let Some(arr) = parsed.get("bgra").and_then(|v| v.as_array()) {
                    Ok(arr
                        .iter()
                        .filter_map(|x| x.as_u64().map(|b| b as u8))
                        .collect())
                } else {
                    Err("bgra or bgra_path required".to_string())
                };

                match bgra_res {
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    Ok(bgra) => {
                        match detect_quest_arrow_candidate(&bgra, width, height, observed_ms) {
                            QuestArrowDetection::Candidate(cand) => {
                                let freshness = parsed
                                    .get("states_observed_ms")
                                    .and_then(|v| v.as_u64())
                                    .map(|states_ms| {
                                        let max_age = parsed
                                            .get("max_staleness_ms")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(DEFAULT_MAX_ARROW_STALENESS_MS);
                                        validate_arrow_freshness(&cand, states_ms, max_age)
                                    });
                                let is_fresh = freshness
                                    .as_ref()
                                    .map(|f| matches!(f, ArrowFreshnessVerdict::Fresh { .. }))
                                    .unwrap_or(true);
                                let freshness_json = freshness.map(|f| match f {
                                    ArrowFreshnessVerdict::Fresh {
                                        screen_radians,
                                        age_ms,
                                    } => serde_json::json!({
                                        "status": "fresh",
                                        "screen_radians": screen_radians,
                                        "age_ms": age_ms,
                                    }),
                                    ArrowFreshnessVerdict::UnknownStale { reason } => {
                                        serde_json::json!({
                                            "status": "unknown_stale",
                                            "reason": reason,
                                        })
                                    }
                                });
                                serde_json::json!({
                                    "ok": is_fresh,
                                    "detected": true,
                                    "is_world_bearing": cand.is_world_bearing,
                                    "observed_ms": cand.observed_ms,
                                    "screen_radians": cand.screen_radians,
                                    "area_fraction": cand.area_fraction,
                                    "bounding_box": {
                                        "x": cand.bounding_box.x,
                                        "y": cand.bounding_box.y,
                                        "width": cand.bounding_box.width,
                                        "height": cand.bounding_box.height,
                                    },
                                    "freshness": freshness_json,
                                })
                                .to_string()
                            }
                            QuestArrowDetection::Rejected {
                                reason,
                                contours_inspected,
                            } => serde_json::json!({
                                "ok": false,
                                "detected": false,
                                "reason": format!("{reason:?}"),
                                "contours_inspected": contours_inspected,
                            })
                            .to_string(),
                        }
                    }
                }
            }
            "w101-decode-registry-identity" => {
                #[cfg(feature = "w101-builtin")]
                {
                    let sentinel = parsed.get("sentinel").and_then(|v| v.as_u64()).unwrap_or(0);
                    let buckets = parsed.get("buckets").and_then(|v| v.as_u64()).unwrap_or(0);
                    let mask = parsed.get("mask").and_then(|v| v.as_u64()).unwrap_or(0);
                    let key = parsed.get("key").and_then(|v| v.as_u64()).unwrap_or(0);
                    let pid = parsed.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if let Some(mem_arr) = parsed.get("memory_bytes").and_then(|v| v.as_array()) {
                        let base = parsed
                            .get("base_addr")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        let mut mock = maelstrom_w101::memory_decoders::SparseMockMemory::default();
                        let bytes: Vec<u8> = mem_arr
                            .iter()
                            .filter_map(|x| x.as_u64().map(|b| b as u8))
                            .collect();
                        mock.write_bytes(base, &bytes);
                        match maelstrom_w101::memory_decoders::decode_client_registry_identity(&mut mock, sentinel, buckets, mask, key) {
                            Ok(id) => serde_json::json!({ "ok": true, "owner_addr": id.owner_addr, "character_id": id.character_id, "stats_addr": id.stats_addr, "nodes_visited": id.nodes_visited }).to_string(),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    } else {
                        #[cfg(windows)]
                        {
                            match crate::client_memory::Win32ReadOnlyMemoryReader::open_pid(pid)
                                .and_then(|mut r| maelstrom_w101::memory_decoders::decode_client_registry_identity(&mut r, sentinel, buckets, mask, key))
                            {
                                Ok(id) => serde_json::json!({ "ok": true, "owner_addr": id.owner_addr, "character_id": id.character_id, "stats_addr": id.stats_addr, "nodes_visited": id.nodes_visited }).to_string(),
                                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = pid;
                            serde_json::json!({ "ok": false, "error": "rpm-windows-only" })
                                .to_string()
                        }
                    }
                }
                #[cfg(not(feature = "w101-builtin"))]
                {
                    serde_json::json!({ "ok": false, "error": "w101-builtin feature disabled" })
                        .to_string()
                }
            }
            "leaf-execute-sequence" => {
                if self.stopped || self.paused || self.lease.is_none() {
                    return serde_json::json!({ "ok": false, "error": "host-not-leased-or-paused" }).to_string();
                }
                let hwnd = parsed
                    .get("hwnd")
                    .and_then(|v| v.as_u64())
                    .or(self.connected_hwnd)
                    .unwrap_or(0);
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                // Same rule as actuate-manifest-action: live sequences use the workspace manifest.
                let live = !parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if live && parsed.get("manifest_json").is_some() {
                    return serde_json::json!({
                        "ok": false,
                        "error": "manifest_json is dry-run only; live dispatch uses the workspace manifest"
                    })
                    .to_string();
                }
                let manifest =
                    if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
                        match maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw) {
                        Ok(m) => m,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                                .to_string()
                        }
                    }
                    } else {
                        match self.mcp.read_workspace_manifest(slug) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        }
                    };
                let actions: Vec<String> = parsed
                    .get("actions")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|s| s.as_str().map(|x| x.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let steps: Vec<crate::leaf_executor::LeafStep<'_>> = actions
                    .iter()
                    .map(|a| crate::leaf_executor::LeafStep {
                        intent: crate::leaf_executor::LeafIntent::ManifestAction {
                            action_id: a.as_str(),
                        },
                        postcondition: None,
                    })
                    .collect();
                let dry_run = parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
                    self.lease_generation.max(1),
                    "rust-job-deck-host",
                    now_ms,
                    5_000,
                );
                if live {
                    if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                        return serde_json::json!({ "ok": false, "error": err }).to_string();
                    }
                }
                let empty_facts = std::collections::BTreeMap::new();
                let receipts = if dry_run {
                    let mock =
                        std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
                    let act = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
                        mock,
                        crate::safe_input_actuator::SafeActuatorConfig::default(),
                    );
                    crate::leaf_executor::execute_verified_leaf_sequence(
                        &manifest,
                        &steps,
                        hwnd,
                        &lease_tok,
                        &self.ll_hook_state,
                        &act,
                        &empty_facts,
                        &empty_facts,
                        true,
                        now_ms,
                    )
                } else {
                    crate::leaf_executor::execute_verified_leaf_sequence(
                        &manifest,
                        &steps,
                        hwnd,
                        &lease_tok,
                        &self.ll_hook_state,
                        &self.live_actuator,
                        &empty_facts,
                        &empty_facts,
                        false,
                        now_ms,
                    )
                };
                serde_json::json!({ "ok": true, "dry_run": dry_run, "receipts": receipts })
                    .to_string()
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
                if let Some(label) = parsed.get("label").and_then(|v| v.as_str()) {
                    let matches: Vec<_> = controls.iter()
                        .filter(|c| c.visible && c.text == label)
                        .map(|c| {
                            let b = c.screen_bounds;
                            serde_json::json!({"handle": c.handle, "class": c.class_name,
                                "enabled": c.enabled, "screen_bounds": [b.left, b.top, b.right, b.bottom]})
                        })
                        .collect();
                    return serde_json::json!({"ok": true, "hwnd": hwnd, "matches": matches})
                        .to_string();
                }
                serde_json::json!({ "ok": true, "count": controls.len() }).to_string()
            }
            "preflight-exe" => {
                let path = parsed
                    .get("exe_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
            "autofill-skeleton" => {
                let trace_json = match parsed.get("trace") {
                    Some(v) if v.is_string() => v.as_str().unwrap_or("").to_string(),
                    Some(v) => v.to_string(),
                    None => parsed
                        .get("trace_json")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                };
                let knowledge_json = parsed.get("knowledge").map(|v| {
                    if let Some(s) = v.as_str() {
                        s.to_string()
                    } else {
                        v.to_string()
                    }
                });
                let knowledge_db_path = parsed.get("knowledge_db_path").and_then(|v| v.as_str());
                let min_occ = parsed
                    .get("min_occurrences")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2) as usize;
                self.mcp.autofill_skeleton_sync(
                    &trace_json,
                    knowledge_json.as_deref(),
                    knowledge_db_path,
                    min_occ,
                )
            }
            "onboard-start" => {
                use maelstrom_core::onboard_packet::{
                    AttachPacket, OnboardPermissionMode, OnboardRunProfile,
                    OnboardTerminalDisposition,
                };
                let pkt_res: Result<AttachPacket, String> =
                    if let Some(p_val) = parsed.get("packet") {
                        serde_json::from_value(p_val.clone())
                            .map_err(|e| format!("invalid AttachPacket: {e}"))
                    } else {
                        let slug = parsed
                            .get("slug")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let mode_res = match parsed.get("mode").and_then(|v| v.as_str()) {
                            Some(m) => OnboardPermissionMode::parse_str(m),
                            None => Ok(OnboardPermissionMode::Observe),
                        };
                        let profile_res = match parsed.get("profile").and_then(|v| v.as_str()) {
                            Some(p) => OnboardRunProfile::parse_str(p),
                            None => Ok(OnboardRunProfile::DryRun),
                        };
                        match (mode_res, profile_res) {
                            (Ok(mode), Ok(profile)) => Ok(AttachPacket {
                                slug,
                                hwnd: parsed.get("hwnd").and_then(|v| v.as_u64()),
                                process_name: parsed
                                    .get("process_name")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                mode,
                                profile,
                                record_path: parsed
                                    .get("record_path")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                expected_build_fingerprint: parsed
                                    .get("expected_build_fingerprint")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                expected_image_sha256: parsed
                                    .get("expected_image_sha256")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                            }),
                            (Err(e), _) | (_, Err(e)) => Err(e),
                        }
                    };
                let pkt = match pkt_res {
                    Ok(p) => p,
                    Err(err) => {
                        return serde_json::json!({ "ok": false, "error": err }).to_string()
                    }
                };
                let demo_trace = parsed.get("demo_trace_json").and_then(|v| v.as_str());
                let kdb = parsed
                    .get("knowledge_db_path")
                    .and_then(|v| v.as_str())
                    .map(Path::new);
                let probe = crate::client_probe::WindowsClientProcessProbe;
                let mut report = crate::onboard_attach::evaluate_attach_packet(
                    self.mcp.games_dir(),
                    &pkt,
                    // A lease taken under another workspace never authorizes Play in this one:
                    // select the workspace first, then acquire.
                    self.lease.is_some() && !self.changes_workspace(&pkt.slug),
                    &probe,
                    demo_trace,
                    kdb,
                    true,
                );
                if report.disposition != OnboardTerminalDisposition::HardBlock
                    && self.changes_workspace(&pkt.slug)
                {
                    if let Err(err) = self.replace_onboard_workspace(&pkt.slug) {
                        report.disposition = OnboardTerminalDisposition::HardBlock;
                        report.live_ready = false;
                        report.block_reason = Some(err);
                    }
                }
                report.cleanup_verified = self.lease.is_none();
                let audit_log = self.data_root.join("onboard.audit.jsonl");
                let ts_label = format!("tick_ms:{now_ms}");
                match crate::audit_chain::append_chained_event(
                    &audit_log,
                    &ts_label,
                    "onboard.start",
                    serde_json::json!({
                        "slug": report.slug,
                        "mode": report.mode,
                        "profile": report.profile,
                        "disposition": report.disposition,
                    }),
                ) {
                    Ok(rec) => report.audit_tip_hash = Some(rec.hash),
                    Err(err) => {
                        report.disposition = OnboardTerminalDisposition::HardBlock;
                        report.live_ready = false;
                        report
                            .block_reason
                            .get_or_insert_with(|| format!("audit append failed: {err:?}"));
                    }
                }
                if report.disposition != OnboardTerminalDisposition::HardBlock {
                    self.selected_workspace = Some(pkt.slug.clone());
                    self.cached_pack = None;
                    self.switch_target(report.resolved_hwnd);
                    #[cfg(windows)]
                    if parsed
                        .get("open_wgc")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        if let Some(hwnd) = report.resolved_hwnd {
                            if let Ok(cap) = crate::wgc_capture::WgcWindowCapturer::open_hwnd(hwnd)
                            {
                                self.wgc_capturer = Some(cap);
                                report.wgc_capture_opened = true;
                            }
                        }
                    }
                }
                let ok = report.disposition != OnboardTerminalDisposition::HardBlock;
                self.active_onboard = Some(report.clone());
                serde_json::json!({ "ok": ok, "report": report }).to_string()
            }
            "onboard-status" => serde_json::json!({
                "ok": true,
                "active": self.active_onboard.is_some(),
                "report": self.active_onboard,
            })
            .to_string(),
            "onboard-stop" => {
                use maelstrom_core::onboard_packet::OnboardTerminalDisposition;
                #[cfg(windows)]
                {
                    self.wgc_capturer = None;
                }
                let _ = self.wasd_modulator.reset();
                self.emergency_release_live_inputs();
                if let Some(lease) = self.lease.take() {
                    let _ = lease.release();
                }
                let recovery_exists = self.recovery_notice_exists();
                let cleanup_ok = !recovery_exists
                    && self.lease.is_none()
                    && self.live_actuator.verify_cleanup().is_ok();
                let cancelled = parsed
                    .get("cancel")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                let Some(mut report) = self.active_onboard.take() else {
                    return serde_json::json!({
                        "ok": cleanup_ok,
                        "active": false,
                        "cleanup_verified": cleanup_ok,
                    })
                    .to_string();
                };
                report.wgc_capture_opened = false;
                report.cleanup_verified = cleanup_ok;
                if !cleanup_ok {
                    report.disposition = OnboardTerminalDisposition::HardBlock;
                    report.block_reason = Some("cleanup-verify failed on onboard-stop".to_string());
                } else if cancelled {
                    report.disposition = OnboardTerminalDisposition::Cancelled;
                } else if report.disposition != OnboardTerminalDisposition::HardBlock {
                    report.disposition = OnboardTerminalDisposition::Complete;
                }
                let audit_log = self.data_root.join("onboard.audit.jsonl");
                let ts_label = format!("tick_ms:{now_ms}");
                match crate::audit_chain::append_chained_event(
                    &audit_log,
                    &ts_label,
                    "onboard.stop",
                    serde_json::json!({
                        "slug": report.slug,
                        "disposition": report.disposition,
                        "cleanup_verified": report.cleanup_verified,
                    }),
                ) {
                    Ok(rec) => report.audit_tip_hash = Some(rec.hash),
                    Err(err) => {
                        report.disposition = OnboardTerminalDisposition::HardBlock;
                        report
                            .block_reason
                            .get_or_insert_with(|| format!("audit append failed: {err:?}"));
                    }
                }
                let ok = cleanup_ok && report.disposition != OnboardTerminalDisposition::HardBlock;
                serde_json::json!({ "ok": ok, "report": report }).to_string()
            }
            "adapter-pin-fingerprint" => {
                let exe_path = parsed
                    .get("exe_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let edition_tag = parsed
                    .get("edition_tag")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let manifest_raw_res: Result<String, String> =
                    if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
                        Ok(raw.to_string())
                    } else {
                        let slug = parsed
                            .get("slug")
                            .and_then(|v| v.as_str())
                            .or(self.selected_workspace.as_deref())
                            .unwrap_or("");
                        match self.mcp.games_dir() {
                            Some(gdir) => {
                                std::fs::read_to_string(gdir.join(slug).join("manifest.json"))
                                    .map_err(|_| format!("manifest.json not found for '{slug}'"))
                            }
                            None => Err("games_dir not configured".to_string()),
                        }
                    };
                match manifest_raw_res.and_then(|raw| {
                    crate::client_preflight::pin_manifest_from_executable(
                        &raw,
                        Path::new(exe_path),
                        edition_tag,
                    )
                }) {
                    Ok((pinned, exe_sha256, updated_manifest_json)) => {
                        self.cached_pack = None;
                        serde_json::json!({
                            "ok": true,
                            "pinned_fingerprint": pinned,
                            "exe_sha256": exe_sha256,
                            "updated_manifest_json": updated_manifest_json,
                        })
                        .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "register-sensor-template" => {
                let tpl_id = parsed
                    .get("template_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let bgra: Vec<u8> = parsed
                    .get("bgra")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|n| n.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_default();
                if tpl_id.trim().is_empty() {
                    return serde_json::json!({ "ok": false, "error": "missing-template-id" })
                        .to_string();
                }
                match self
                    .foveated_sensors
                    .register_template(tpl_id, width, height, bgra)
                {
                    Ok(()) => serde_json::json!({ "ok": true, "template_id": tpl_id }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "fn-request-eval" => {
                use maelstrom_core::operation_envelope::{
                    FactEvaluationContext, OperationEnvelopeV1, TypedFunctionRequest,
                };
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("")
                    .to_string();
                let manifest =
                    if let Some(raw) = parsed.get("manifest_json").and_then(|v| v.as_str()) {
                        match maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                                    .to_string()
                            }
                        }
                    } else {
                        match self.mcp.read_workspace_manifest(&slug) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        }
                    };
                let env_val = parsed
                    .get("envelope")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let envelope: OperationEnvelopeV1<TypedFunctionRequest> =
                    match serde_json::from_value(env_val) {
                        Ok(e) => e,
                        Err(err) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid OperationEnvelopeV1: {err}")
                            })
                            .to_string()
                        }
                    };
                let mut ctx = FactEvaluationContext {
                    modal_flags: parsed
                        .get("modal_flags")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32,
                    ..FactEvaluationContext::default()
                };
                let use_resident_context = parsed
                    .get("use_resident_context")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if use_resident_context {
                    // Populate executor precondition facts from resident MaelstromDataServer,
                    // enforcing the same target-window attribution rule on observed vitals so
                    // unattributed or foreign-window vitals never satisfy preconditions.
                    let resident_ctx = self.data_server.categorized.context();
                    let resident_res = self.data_server.categorized.resources();
                    let vitals_match_target = match (
                        resident_ctx.observation_identity.as_ref(),
                        resident_res.observation_identity.as_ref(),
                    ) {
                        (Some(ctx_id), Some(res_id)) => {
                            ctx_id.game_id == res_id.game_id
                                && ctx_id.target_pid == res_id.target_pid
                                && ctx_id.target_hwnd == res_id.target_hwnd
                        }
                        _ => false,
                    };
                    let explicit_obs_now_ms = parsed.get("now_ms").and_then(|v| v.as_u64());
                    let current_host_ms = self.effective_host_ms(now_ms);
                    let vitals_recent = matches!(
                        (
                            resident_ctx.observation_identity.as_ref(),
                            resident_res.observation_identity.as_ref(),
                        ),
                        (Some(ctx_id), Some(res_id))
                            if resident_vitals_recent(
                                ctx_id.captured_ms,
                                res_id.captured_ms,
                                explicit_obs_now_ms,
                                self.vitals_recorded_host_ms,
                                current_host_ms,
                                self.host_clock_ms.is_some(),
                            )
                    );
                    if vitals_match_target && vitals_recent {
                        if let Some(hr) = resident_res.observed_vitals.health_ratio {
                            ctx.ratios.insert("vital.health_ratio".to_string(), hr);
                        }
                        if let Some(mr) = resident_res.observed_vitals.mana_ratio {
                            ctx.ratios.insert("vital.mana_ratio".to_string(), mr);
                        }
                        if let Some(er) = resident_res.observed_vitals.energy_ratio {
                            ctx.ratios.insert("vital.energy_ratio".to_string(), er);
                        }
                    }
                    if let Some(prompt) = &resident_ctx.active_ui_prompt {
                        ctx.texts
                            .insert("ui.interaction_prompt".to_string(), prompt.clone());
                    }
                    if let Some(obj) = resident_ctx
                        .tracked_quest
                        .as_ref()
                        .and_then(|q| q.objective_text.as_ref())
                    {
                        ctx.texts.insert("quest.objective".to_string(), obj.clone());
                    }
                }
                if let Some(rmap) = parsed.get("ratios").and_then(|v| v.as_object()) {
                    for (k, v) in rmap {
                        // Under resident context the vitals come from the observed window only; a
                        // caller value must not stand in for a reading that was lost.
                        if use_resident_context && k.starts_with("vital.") {
                            continue;
                        }
                        if let Some(f) = v.as_f64() {
                            ctx.ratios.insert(k.clone(), f);
                        }
                    }
                }
                if let Some(tmap) = parsed.get("texts").and_then(|v| v.as_object()) {
                    for (k, v) in tmap {
                        if let Some(s) = v.as_str() {
                            ctx.texts.insert(k.clone(), s.to_string());
                        }
                    }
                }
                let receipt = self.fn_router.resolve(&envelope, &manifest, &ctx, None);
                serde_json::json!({
                    "ok": true,
                    "physical_input_dispatched": false,
                    "receipt": receipt,
                })
                .to_string()
            }
            "ui-menu-traverse" => {
                use maelstrom_core::ui_transaction::{
                    execute_menu_path_with_observations, plan_menu_path, MenuGraphSpec,
                    UiTxObservation,
                };
                let graph_val = parsed
                    .get("graph")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let graph: MenuGraphSpec = match serde_json::from_value(graph_val) {
                    Ok(g) => g,
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("invalid MenuGraphSpec: {e}")
                        })
                        .to_string()
                    }
                };
                let start = parsed
                    .get("start_node")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let goal = parsed
                    .get("goal_node")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if let Some(hops_val) = parsed.get("hop_observations") {
                    let hops: Vec<Vec<UiTxObservation>> =
                        match serde_json::from_value(hops_val.clone()) {
                            Ok(h) => h,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid hop_observations: {e}")
                                })
                                .to_string()
                            }
                        };
                    match execute_menu_path_with_observations(&graph, start, goal, &hops) {
                        Ok(receipts) => {
                            serde_json::json!({ "ok": true, "committed_hops": receipts })
                                .to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                } else {
                    match plan_menu_path(&graph, start, goal) {
                        Ok(edges) => {
                            serde_json::json!({ "ok": true, "planned_edges": edges }).to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "plc-rung-dryrun" => {
                use maelstrom_core::ladder_logic::LadderRung;
                use maelstrom_core::plc_watchdog_supervisor::dry_run_rungs_against_tags;
                let rungs_val = parsed
                    .get("rungs")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([]));
                let rungs: Vec<LadderRung> = match serde_json::from_value(rungs_val) {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("invalid rungs: {e}")
                        })
                        .to_string()
                    }
                };
                let mut tags = std::collections::BTreeMap::new();
                if let Some(tmap) = parsed.get("tags").and_then(|v| v.as_object()) {
                    for (k, v) in tmap {
                        if let Some(f) = v.as_f64() {
                            tags.insert(k.clone(), f);
                        }
                    }
                }
                let dt_ms = parsed
                    .get("delta_time_ms")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(50.0);
                let report = dry_run_rungs_against_tags(&rungs, &tags, dt_ms);
                serde_json::json!({ "ok": true, "report": report }).to_string()
            }
            "watchdog-escalate" => {
                use maelstrom_core::ach_diagnosis::AchSensorEvidence;
                use maelstrom_core::ladder_logic::LadderRung;
                use maelstrom_core::plc_watchdog_supervisor::{
                    resolve_escalation_response, CardScanRequest,
                };
                // Fail closed BEFORE mutating `self.plc_supervisor` or `self.step_counter` if
                // required evidence fields are missing or optional inputs are malformed.
                let Some(card_id) = parsed
                    .get("card_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "watchdog-escalate requires non-empty string card_id"
                    })
                    .to_string();
                };
                let Some(proper_elapsed_ms) =
                    parsed.get("proper_elapsed_ms").and_then(|v| v.as_u64())
                else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "watchdog-escalate requires u64 proper_elapsed_ms"
                    })
                    .to_string();
                };
                let Some(raw_ach) = parsed.get("ach_evidence") else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "watchdog-escalate requires ach_evidence object"
                    })
                    .to_string();
                };
                let ach_evidence: AchSensorEvidence = match serde_json::from_value(raw_ach.clone())
                {
                    Ok(ev) => ev,
                    Err(err) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("invalid ach_evidence: {err}")
                        })
                        .to_string();
                    }
                };
                let rungs: Vec<LadderRung> = match parsed.get("rungs") {
                    None | Some(serde_json::Value::Null) => Vec::new(),
                    Some(v) => match serde_json::from_value(v.clone()) {
                        Ok(r) => r,
                        Err(err) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid rungs: {err}")
                            })
                            .to_string();
                        }
                    },
                };
                let mut tags = std::collections::BTreeMap::new();
                match parsed.get("tags") {
                    None | Some(serde_json::Value::Null) => {}
                    Some(serde_json::Value::Object(tmap)) => {
                        for (k, v) in tmap {
                            let Some(f) = v.as_f64().filter(|n| n.is_finite()) else {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid non-finite tag value for '{k}'")
                                })
                                .to_string();
                            };
                            tags.insert(k.clone(), f);
                        }
                    }
                    Some(_) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": "invalid tags: expected JSON object"
                        })
                        .to_string();
                    }
                }
                let valid_next_card_ids: Vec<String> = match parsed.get("valid_next_card_ids") {
                    None | Some(serde_json::Value::Null) => Vec::new(),
                    Some(v) => match serde_json::from_value(v.clone()) {
                        Ok(ids) => ids,
                        Err(err) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid valid_next_card_ids: {err}")
                            })
                            .to_string();
                        }
                    },
                };
                let delta_time_ms = match parsed.get("delta_time_ms") {
                    None | Some(serde_json::Value::Null) => 50.0,
                    Some(v) => match v.as_f64().filter(|n| n.is_finite() && *n >= 0.0) {
                        Some(dt) => dt,
                        None => {
                            return serde_json::json!({
                                "ok": false,
                                "error": "invalid delta_time_ms: expected finite non-negative number"
                            })
                            .to_string();
                        }
                    },
                };
                if let (Some(min_ms), Some(max_ms)) = (
                    parsed.get("min_duration_ms").and_then(|v| v.as_u64()),
                    parsed.get("max_duration_ms").and_then(|v| v.as_u64()),
                ) {
                    self.plc_supervisor.set_watchdog_bounds(min_ms, max_ms);
                }
                if let Some(fallback) = parsed.get("safe_fallback_card_id").and_then(|v| v.as_str())
                {
                    if !fallback.trim().is_empty() {
                        self.plc_supervisor.set_safe_fallback_card(fallback);
                    }
                }
                if let Some(variance) = parsed
                    .get("belief_variance")
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite())
                {
                    self.plc_supervisor.belief_mut().variance = variance.max(0.0);
                }
                let hard_stop_or_takeover = self
                    .ll_hook_state
                    .hard_stop
                    .load(std::sync::atomic::Ordering::Acquire)
                    || self
                        .ll_hook_state
                        .human_takeover
                        .load(std::sync::atomic::Ordering::Acquire);
                self.step_counter += 1;
                let op_id = format!("scan-{}", self.step_counter);
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let req = CardScanRequest {
                    card_id,
                    rungs: &rungs,
                    input_tags: &tags,
                    delta_time_ms,
                    proper_elapsed_ms,
                    now_ms,
                    supervisor_paused: self.paused || self.stopped,
                    hard_stop_or_takeover,
                    ach_evidence,
                    valid_next_card_ids,
                };
                match self.scheduler.run_guarded_card_scan(
                    &op_id,
                    &mut self.plc_supervisor,
                    req,
                    &cancel,
                ) {
                    Ok((op_state, Some(eval))) => {
                        let resolution = eval.callout.as_ref().map(|callout| {
                            let cand = parsed.get("candidate_card_id").and_then(|v| v.as_str());
                            let timed_out = parsed
                                .get("timed_out")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            resolve_escalation_response(callout, cand, timed_out)
                        });
                        serde_json::json!({
                            "ok": true,
                            "operation_id": op_id,
                            "operation_state": op_state,
                            "evaluation": eval,
                            "resolution": resolution,
                        })
                        .to_string()
                    }
                    Ok((op_state, None)) => serde_json::json!({
                        "ok": false,
                        "operation_id": op_id,
                        "operation_state": op_state,
                        "error": "scan-not-executed",
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "shadow-record" => {
                let ts_ms = parsed
                    .get("timestamp_ms")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(now_ms as f64);
                let pred = parsed
                    .get("predicted_heading_rad")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                let human = parsed
                    .get("human_heading_rad")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                let threshold_rad = parsed
                    .get("threshold_rad")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.35);
                self.shadow_observer.record(ts_ms, pred, human);
                let report = self.shadow_observer.report();
                let bookmarks = self.shadow_observer.disagreement_bookmarks(threshold_rad);
                let mut persisted = 0usize;
                if let (Some(db_path), Some(ep_id)) = (
                    self.mcp.replay_db_path(),
                    parsed.get("episode_id").and_then(|v| v.as_str()),
                ) {
                    let slug = parsed
                        .get("slug")
                        .and_then(|v| v.as_str())
                        .or(self.selected_workspace.as_deref())
                        .unwrap_or("default");
                    if let Ok(store) = crate::replay_index::ReplayIndexStore::open(db_path) {
                        persisted = store
                            .upsert_shadow_bookmarks(slug, ep_id, &bookmarks)
                            .unwrap_or(0);
                    }
                }
                serde_json::json!({
                    "ok": true,
                    "sample_count": report.sample_count,
                    "mean_angular_error_deg": report.mean_angular_error_deg,
                    "aligned_ratio": report.aligned_ratio,
                    "bookmarks": bookmarks,
                    "persisted_bookmarks": persisted,
                })
                .to_string()
            }
            "evidence-chain-upsert" => {
                let Some(db_path) = self.mcp.replay_db_path() else {
                    return serde_json::json!({ "ok": false, "error": "replay_db_path not bound" })
                        .to_string();
                };
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                let decision_id = parsed
                    .get("decision_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let chain_val = parsed
                    .get("chain")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let chain: maelstrom_core::decision_record::EvidenceChain =
                    match serde_json::from_value(chain_val) {
                        Ok(c) => c,
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid EvidenceChain: {e}")
                            })
                            .to_string()
                        }
                    };
                match crate::replay_index::ReplayIndexStore::open(db_path)
                    .and_then(|s| s.upsert_evidence_chain(slug, decision_id, &chain))
                {
                    Ok(()) => serde_json::json!({
                        "ok": true,
                        "slug": slug,
                        "decision_id": decision_id,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "evidence-chain-query" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                let decision_id = parsed.get("decision_id").and_then(|v| v.as_str());
                let episode_id = parsed.get("episode_id").and_then(|v| v.as_str());
                self.mcp
                    .query_evidence_chains_sync(slug, decision_id, episode_id)
            }
            "multi-radix-canvas" => {
                use maelstrom_core::frame_sensors::{self, SensorReading};
                use maelstrom_core::multi_radix_frame::{
                    compute_haar_wavelet_energy_64x64, project_bgra_to_64x64_luma,
                    should_wake_vlm_on_canvas_delta, MultiRadixCodec, GRID_CELLS, GRID_SIDE,
                    VIT_PATCH_16,
                };
                self.step_counter += 1;
                let tick = self.step_counter;

                // 1. Collect live resident governance, fresh observed vitals, observed heading, and
                //    any caller-supplied deterministic `sensor_readings` into the Ring-0 adapter.
                let mut readings = vec![SensorReading::Lease {
                    held: self.lease.is_some(),
                    paused: self.paused,
                    stopped: self.stopped,
                }];
                let current_host_ms = self.effective_host_ms(now_ms);
                let explicit_obs_now_ms = parsed.get("now_ms").and_then(|v| v.as_u64());
                let res_snap = self.data_server.categorized.resources();
                let ctx_snap = self.data_server.categorized.context();
                let vitals_fresh = matches!(
                    (
                        ctx_snap.observation_identity.as_ref(),
                        res_snap.observation_identity.as_ref(),
                    ),
                    (Some(ctx_id), Some(res_id))
                        if resident_vitals_recent(
                            ctx_id.captured_ms,
                            res_id.captured_ms,
                            explicit_obs_now_ms,
                            self.vitals_recorded_host_ms,
                            current_host_ms,
                            self.host_clock_ms.is_some(),
                        )
                );
                if vitals_fresh {
                    if let Some(hp) = res_snap
                        .observed_vitals
                        .health_ratio
                        .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    {
                        readings.push(SensorReading::Budget {
                            level: (hp * 15.0).round() as u8,
                        });
                    }
                }
                if let Some(yaw_rad) = ctx_snap.observed_yaw_rad.filter(|v| v.is_finite()) {
                    readings.push(SensorReading::Heading {
                        degrees: yaw_rad.to_degrees(),
                    });
                }
                if let Some(extra) = parsed.get("sensor_readings") {
                    match serde_json::from_value::<Vec<SensorReading>>(extra.clone()) {
                        Ok(more) => readings.extend(more),
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid sensor_readings: {e}"),
                            })
                            .to_string();
                        }
                    }
                }
                let sensor_report =
                    frame_sensors::apply(&mut self.multi_radix_frame, tick, &readings);

                // 2. Optionally project an inline BGRA frame (or cached WGC frame when
                //    `use_cached_wgc: true`) onto the sensor luma rows (`33..48`, or full `0..64`
                //    when `project_full_luma: true`).
                let inline_bgra: Option<Vec<u8>> =
                    parsed.get("bgra").and_then(|v| v.as_array()).map(|arr| {
                        arr.iter()
                            .filter_map(|n| n.as_u64().map(|b| b as u8))
                            .collect()
                    });
                let full_luma = parsed
                    .get("project_full_luma")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut frame_projected = false;
                let mut luma_cells = [0u16; GRID_CELLS];
                if let Some(ref bgra) = inline_bgra {
                    let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if let Err(err) =
                        project_bgra_to_64x64_luma(bgra, width, height, &mut luma_cells)
                    {
                        return serde_json::json!({ "ok": false, "error": err }).to_string();
                    }
                    frame_projected = true;
                } else if parsed
                    .get("use_cached_wgc")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    #[cfg(windows)]
                    if let Some(ref cap) = self.wgc_capturer {
                        if let Some(cached) = cap.latest_cached_frame() {
                            if project_bgra_to_64x64_luma(
                                &cached.bgra,
                                cached.width,
                                cached.height,
                                &mut luma_cells,
                            )
                            .is_ok()
                            {
                                frame_projected = true;
                            }
                        }
                    }
                }

                {
                    let mut truth = self.multi_radix_frame.truth_writer();
                    if frame_projected {
                        let y_range = if full_luma { 0..GRID_SIDE } else { 33..48 };
                        for gy in y_range {
                            for gx in 0..GRID_SIDE {
                                truth.write_ro_cell(gx, gy, luma_cells[gy * GRID_SIDE + gx]);
                            }
                        }
                    }
                    if let Some(ro_updates) = parsed.get("ro_updates").and_then(|v| v.as_array()) {
                        for item in ro_updates {
                            let gx = item.get("gx").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            let gy = item.get("gy").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            let word =
                                item.get("word").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
                            truth.write_ro_cell(gx, gy, word);
                        }
                    }
                }
                if let Some(rw_updates) = parsed.get("rw_proposals").and_then(|v| v.as_array()) {
                    let mut util = self.multi_radix_frame.utility_view();
                    for item in rw_updates {
                        let slot = item.get("slot").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                        let word = item.get("word").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
                        let _ = util.propose_rw_slot(slot, word);
                    }
                }
                let haar_floor = parsed
                    .get("haar_energy_floor")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(64) as u32;
                let haar = compute_haar_wavelet_energy_64x64(
                    self.multi_radix_frame.ro_cells(),
                    haar_floor,
                );
                let dirty_ro = self.multi_radix_frame.popcnt_dirty_ro_cells();
                let min_dirty = parsed
                    .get("vlm_wake_threshold")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(8) as u32;
                let wake_vlm = should_wake_vlm_on_canvas_delta(dirty_ro, min_dirty, false);
                let patch_px = parsed
                    .get("patch_px")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(VIT_PATCH_16 as u64) as usize;
                let mut b36 = [0u8; 7];
                let tick_id = MultiRadixCodec::encode_base36_u32(tick as u32, &mut b36).to_string();
                serde_json::json!({
                    "ok": true,
                    "tick_seq": tick,
                    "tick_base36": tick_id,
                    "dirty_ro_cells": dirty_ro,
                    "rw_dirty_mask": self.multi_radix_frame.rw_dirty_mask(),
                    "canvas_side_px": 64usize.saturating_mul(patch_px),
                    "wake_vlm": wake_vlm,
                    "sensor_report": sensor_report,
                    "frame_projected": frame_projected,
                    "haar_peak_tile": haar.peak_tile_index,
                    "haar_active_tiles": haar.active_tiles_above_floor,
                })
                .to_string()
            }
            "ai-utility-adjudicate" => {
                use maelstrom_core::intelligence_ladder::{
                    adjudicate_ai_utility_output, AiUtilityRole, TruthGateInput,
                };
                let role: AiUtilityRole = parsed
                    .get("role")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(AiUtilityRole::Diagnose);
                let diag_code = parsed
                    .get("diagnostic_code")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let target_span = parsed
                    .get("target_span")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let cycle_breaker_clear = if !diag_code.is_empty() || !target_span.is_empty() {
                    self.cycle_breaker
                        .record_or_halt(diag_code, target_span)
                        .is_ok()
                } else {
                    true
                };
                let verdict = adjudicate_ai_utility_output(&TruthGateInput {
                    role,
                    reported_model_confidence: parsed
                        .get("reported_model_confidence")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32,
                    schema_valid: parsed
                        .get("schema_valid")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    checksum_verified: parsed
                        .get("checksum_verified")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    conservation_bounds_ok: parsed
                        .get("conservation_bounds_ok")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    cycle_breaker_clear,
                });
                serde_json::json!({
                    "ok": true,
                    "verdict": verdict,
                    "cycle_breaker_clear": cycle_breaker_clear,
                })
                .to_string()
            }
            "soak-sandbox-run" => {
                let mut cfg = crate::soak_harness::SandboxGremlinConfig::default();
                if let Some(ticks) = parsed.get("total_ticks").and_then(|v| v.as_u64()) {
                    cfg.total_ticks = ticks.clamp(1, 50_000);
                }
                let audit_path = self.data_root.join("soak.audit.jsonl");
                match crate::soak_harness::run_sandbox_soak_with_gremlins(&cfg, Some(&audit_path)) {
                    Ok(report) => {
                        serde_json::json!({ "ok": report.passed, "report": report }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "scheduler-pacing-eval" => {
                use maelstrom_core::durable_scheduler::{
                    MisfirePolicy, ScheduledDeadlineTask, SessionPacingEnvelope,
                };
                if let (Some(max_ms), Some(cool_ms)) = (
                    parsed.get("max_continuous_ms").and_then(|v| v.as_u64()),
                    parsed.get("cooldown_ms").and_then(|v| v.as_u64()),
                ) {
                    self.scheduler
                        .configure_session_pacing(Some(SessionPacingEnvelope {
                            max_continuous_ms: max_ms,
                            cooldown_ms: cool_ms,
                        }));
                }
                if let Some(delta_ms) = parsed.get("active_delta_ms").and_then(|v| v.as_u64()) {
                    self.scheduler.record_active_runtime(delta_ms, now_ms);
                }
                let policy: MisfirePolicy = parsed
                    .get("misfire_policy")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(MisfirePolicy::Coalesce);
                let missed = parsed
                    .get("missed_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32;
                let tasks: Vec<ScheduledDeadlineTask> = parsed
                    .get("tasks")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let mut resume_step = None;
                if let Some(wf_id) = parsed.get("workflow_id").and_then(|v| v.as_str()) {
                    if let (Some(step_idx), Some(card_id)) = (
                        parsed.get("commit_step_index").and_then(|v| v.as_u64()),
                        parsed.get("commit_card_id").and_then(|v| v.as_str()),
                    ) {
                        match self.scheduler.commit_workflow_milestone(
                            wf_id,
                            step_idx as usize,
                            card_id,
                        ) {
                            Ok(next) => resume_step = Some(next),
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        }
                    } else if let Ok(next) = self.scheduler.load_workflow_resume_step(wf_id) {
                        resume_step = Some(next);
                    }
                }
                let report = self
                    .scheduler
                    .evaluate_pacing_and_misfires(policy, missed, &tasks);
                serde_json::json!({
                    "ok": true,
                    "pacing": report,
                    "workflow_resume_step": resume_step,
                })
                .to_string()
            }
            "boss-key-f12" => {
                use maelstrom_core::multi_radix_frame::MultiRadixStateFrame;
                use maelstrom_core::privacy_gate::execute_boss_key_teardown;
                let receipt = execute_boss_key_teardown(&mut self.content_gate_mode);
                self.stopped = true;
                self.paused = true;
                let _ = self.wasd_modulator.reset();
                self.emergency_release_live_inputs();
                self.dispatch_supervisor.stop(now_ms as f64);
                self.lease = None;
                self.active_onboard = None;
                *self.multi_radix_frame = MultiRadixStateFrame::new();
                *self.ca_grid = maelstrom_core::multi_radix_frame::CaRefractoryGrid64x64::new();
                *self.aer_tracker = maelstrom_core::delta_vision::AerVisionTracker::default();
                self.target_tracker.clear();
                self.card_stack = maelstrom_core::card_stack::StackResolver::new(5_000);
                self.cycle_breaker.clear();
                if let Ok(mut ring) = self.audio_ring.lock() {
                    *ring = crate::wasapi_loopback::ProcessAudioRing::new(16_000, 4096);
                }
                self.ll_hook_state
                    .hard_stop
                    .store(true, std::sync::atomic::Ordering::Release);
                #[cfg(windows)]
                {
                    self.wgc_capturer = None;
                    self.audio_pump = None;
                }
                serde_json::json!({
                    "ok": true,
                    "stopped": true,
                    "receipt": receipt,
                    "egress_policy": self.egress_policy,
                })
                .to_string()
            }
            "egress-policy-check" => {
                use maelstrom_core::privacy_gate::is_egress_permitted;
                let host = parsed.get("host").and_then(|v| v.as_str()).unwrap_or("");
                let permitted = is_egress_permitted(self.egress_policy, host);
                serde_json::json!({
                    "ok": true,
                    "host": host,
                    "egress_policy": self.egress_policy,
                    "permitted": permitted,
                })
                .to_string()
            }
            "card-stack-step" => self.handle_card_stack_step(&parsed),
            "hdc-som-classify" => self.handle_hdc_som_classify(&parsed),
            "differential-lineage-eval" => self.handle_differential_lineage_eval(&parsed, now_ms),
            "target-track-step" => self.handle_target_track_step(&parsed),
            "mpck-inspect"
            | "mpck-verify"
            | "mpck-verify-sidecars"
            | "mpck-diff"
            | "mpck-pack-workspace"
            | "mpck-convert-si" => self.handle_mpck_command(&cmd, &parsed),
            "repro-redact-text" => {
                let text = parsed.get("text").and_then(|v| v.as_str()).unwrap_or("");
                let (redacted_text, redactions) =
                    maelstrom_core::repro_bundle::redact_sensitive_text(text);
                serde_json::json!({
                    "ok": true,
                    "redacted_text": redacted_text,
                    "redactions": redactions,
                })
                .to_string()
            }
            "replay-purge-expired" => {
                let db_path = parsed.get("db_path").and_then(|v| v.as_str()).unwrap_or("");
                let now_ms = parsed.get("now_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                let ttl_ms = parsed.get("ttl_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                if db_path.trim().is_empty() {
                    serde_json::json!({ "ok": false, "error": "db_path required" }).to_string()
                } else {
                    match crate::replay_index::ReplayIndexStore::open(Path::new(db_path))
                        .and_then(|store| store.purge_expired_episodes(now_ms, ttl_ms))
                    {
                        Ok(purged) => serde_json::json!({
                            "ok": true,
                            "purged": purged,
                        })
                        .to_string(),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "dst-soak-replay" => {
                let seed = parsed.get("seed").and_then(|v| v.as_u64()).unwrap_or(42);
                let ticks = parsed
                    .get("virtual_ticks")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(160) as u32;
                let report = crate::soak_harness::run_dst_fault_simulation(seed, ticks);
                serde_json::json!({ "ok": report.passed, "report": report }).to_string()
            }
            "dst-multi-game" => {
                let seed = parsed.get("seed").and_then(|v| v.as_u64()).unwrap_or(42);
                let ticks_per_game = parsed
                    .get("ticks_per_game")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(150) as u32;
                match crate::soak_harness::run_closed_loop_multi_game_dst(seed, ticks_per_game) {
                    Ok(report) => {
                        serde_json::json!({ "ok": report.passed, "report": report }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "conformal-drift-eval" => {
                let calib: Vec<f64> = parsed
                    .get("calibration_residuals")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_default();
                let live: Vec<f64> = parsed
                    .get("live_residuals")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_default();
                let alpha = parsed.get("alpha").and_then(|v| v.as_f64()).unwrap_or(0.05);
                let ph_delta = parsed
                    .get("ph_delta")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.01);
                let ph_lambda = parsed
                    .get("ph_lambda")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.4);
                let report = maelstrom_core::conformal_drift::evaluate_conformal_drift(
                    &calib, &live, alpha, ph_delta, ph_lambda,
                );
                serde_json::json!({ "ok": true, "report": report }).to_string()
            }
            "replay-scorecard-eval" => {
                let report_json = parsed
                    .get("report_json")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let thresholds = maelstrom_core::replay_scorecard::ReplayScorecardThresholds {
                    min_labeled_cases: parsed
                        .get("min_labeled_cases")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(20) as usize,
                    min_labeled_coverage: parsed
                        .get("min_labeled_coverage")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.5),
                    min_accuracy: parsed
                        .get("min_accuracy")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.95),
                };
                match maelstrom_core::replay_scorecard::score_replay_report_json(
                    report_json,
                    thresholds,
                ) {
                    Ok(scorecard) => {
                        serde_json::json!({ "ok": true, "scorecard": scorecard }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "anytime-budget-eval" => {
                let total_us = parsed
                    .get("total_budget_us")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(16_600) as u32;
                let baseline_us = parsed
                    .get("baseline_us")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1_000) as u32;
                let mut budget = maelstrom_core::anytime_budget::AnytimeTickBudget::new(total_us);
                budget.commit_safe_baseline(baseline_us);
                if let Some(stages) = parsed.get("stages").and_then(|v| v.as_array()) {
                    for st in stages {
                        let id = st
                            .get("stage_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("stage");
                        let est = st
                            .get("estimated_p99_us")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(1_000) as u32;
                        let act = st
                            .get("actual_us")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(est as u64) as u32;
                        let _ = budget.evaluate_stage(id, est, act);
                    }
                }
                serde_json::json!({ "ok": true, "budget": budget }).to_string()
            }
            "multiview-hardflow-eval" => {
                let views: Vec<maelstrom_core::multiview_agreement::SensorViewObservation> = parsed
                    .get("views")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let min_views = parsed
                    .get("min_distinct_views")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2) as usize;
                let mv = maelstrom_core::multiview_agreement::evaluate_multiview_agreement(
                    &views, min_views,
                );
                let proposed = parsed
                    .get("proposed_action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let admissible: Vec<String> = parsed
                    .get("admissible_actions")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let fallback = parsed.get("safe_fallback").and_then(|v| v.as_str());
                let mut policy = maelstrom_core::permission_floor::PermissionPolicy::default();
                let _ = policy.add_rule_str("allow * *");
                let proj =
                    maelstrom_core::multiview_agreement::project_proposal_to_admissible_action(
                        proposed,
                        &admissible,
                        fallback,
                        &policy,
                        &maelstrom_core::permission_floor::PermissionActor::Human,
                    );
                serde_json::json!({
                    "ok": true,
                    "multiview": mv,
                    "projection": proj,
                })
                .to_string()
            }
            "hardware-profile" => {
                if let Some(reason) = parsed.get("step_down_reason").and_then(|v| v.as_str()) {
                    if !reason.trim().is_empty() {
                        self.autoscale_plan = self.autoscale_plan.step_down_on_pressure(reason);
                    }
                }
                serde_json::json!({
                    "ok": true,
                    "hardware": self.hardware_profile,
                    "autoscale_plan": self.autoscale_plan,
                })
                .to_string()
            }
            "replay-export-timeline" => {
                let db_path = parsed.get("db_path").and_then(|v| v.as_str()).unwrap_or("");
                let ws = parsed
                    .get("workspace_slug")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let ep = parsed
                    .get("episode_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if db_path.trim().is_empty() || ws.trim().is_empty() || ep.trim().is_empty() {
                    serde_json::json!({ "ok": false, "error": "db_path, workspace_slug, and episode_id required" })
                        .to_string()
                } else {
                    match crate::replay_index::ReplayIndexStore::open(Path::new(db_path))
                        .and_then(|store| store.export_episode_timeline_jsonl(ws, ep))
                    {
                        Ok(jsonl) => {
                            serde_json::json!({ "ok": true, "timeline_jsonl": jsonl }).to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "build-spec-validate" => {
                let spec_val = parsed
                    .get("build_spec")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let bound: Vec<String> = parsed
                    .get("bound_capabilities")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                match serde_json::from_value::<maelstrom_core::universal_goal::BuildSpec>(spec_val) {
                    Ok(spec) => {
                        let report = spec.validate(&bound);
                        serde_json::json!({ "ok": report.ok, "report": report }).to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": format!("invalid build_spec: {e}") }).to_string(),
                }
            }
            "portfolio-schedule-eval" => {
                let cands_val = parsed
                    .get("candidates")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let ctx_val = parsed
                    .get("context")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                match (
                    serde_json::from_value::<Vec<maelstrom_core::universal_goal::PortfolioCandidate>>(cands_val),
                    serde_json::from_value::<maelstrom_core::universal_goal::PortfolioEvalContext>(ctx_val),
                ) {
                    (Ok(cands), Ok(ctx)) => {
                        let eval = maelstrom_core::universal_goal::WorkspacePortfolioScheduler::evaluate(&cands, &ctx);
                        serde_json::json!({ "ok": true, "evaluation": eval }).to_string()
                    }
                    (Err(e), _) => serde_json::json!({ "ok": false, "error": format!("invalid candidates: {e}") }).to_string(),
                    (_, Err(e)) => serde_json::json!({ "ok": false, "error": format!("invalid context: {e}") }).to_string(),
                }
            }
            "virtual-gamepad-report" => {
                // Observe-only report encoder: never opens a device or dispatches input.
                use maelstrom_core::wasd_modulator::{SomaticControlFrame, TractionEnvelope};
                let somatic = parsed.get("somatic_frame");
                let traction = parsed.get("traction_envelope");
                match (somatic, traction) {
                    (Some(s), Some(t)) => match (
                        serde_json::from_value::<SomaticControlFrame>(s.clone()),
                        serde_json::from_value::<TractionEnvelope>(t.clone()),
                    ) {
                        (Ok(frame), Ok(envelope)) => {
                            let report = crate::virtual_gamepad::GamepadReport::from_somatic(
                                frame, envelope,
                            );
                            let bytes = report.encode_xusb();
                            self.publish_host_action_receipt(
                                None,
                                "virtual-gamepad-report",
                                true,
                                true,
                                "Observe-only XUSB report encoded; no device dispatched",
                            );
                            serde_json::json!({
                                "ok": true, "observe_only": true,
                                "capability": crate::virtual_gamepad::REGISTRY.provides[0].capability,
                                "backend": "unavailable", "backend_available": false,
                                "report": report, "xusb_bytes": bytes.to_vec(),
                            })
                            .to_string()
                        }
                        (a, b) => serde_json::json!({
                            "ok": false, "error": "invalid somatic_frame or traction_envelope",
                            "detail": format!("{a:?} {b:?}"),
                        })
                        .to_string(),
                    },
                    _ => serde_json::json!({
                        "ok": false, "error": "somatic_frame and traction_envelope required",
                    })
                    .to_string(),
                }
            }
            "local-inference-probe" => {
                // Bounds-only validation of a loopback/private-LAN endpoint. No HTTP is sent.
                use crate::local_inference_transport::LocalInferenceEndpoint;
                use maelstrom_core::privacy_gate::EgressPolicy;
                let endpoint = LocalInferenceEndpoint {
                    endpoint_id: parsed
                        .get("endpoint_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    host: parsed
                        .get("host")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    port: parsed.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    path: parsed
                        .get("path")
                        .and_then(|v| v.as_str())
                        .unwrap_or("/v1/chat/completions")
                        .to_string(),
                    model: parsed
                        .get("model")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    egress_policy: EgressPolicy::LocalOnly,
                };
                match endpoint.validate() {
                    Ok(addr) => {
                        self.publish_host_action_receipt(
                            None,
                            "local-inference-probe",
                            true,
                            true,
                            "Observe-only endpoint validated; no HTTP request sent",
                        );
                        serde_json::json!({
                            "ok": true, "observe_only": true,
                            "capability": crate::local_inference_transport::REGISTRY.provides[0].capability,
                            "endpoint": addr.to_string(),
                        })
                        .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "mpck-inspect-routines" => {
                let mpck_path = parsed
                    .get("mpck_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if mpck_path.trim().is_empty() {
                    serde_json::json!({ "ok": false, "error": "mpck_path required" }).to_string()
                } else {
                    match crate::mpck_tools::mpck_inspect_routines_file(Path::new(mpck_path)) {
                        Ok(routines) => {
                            serde_json::json!({ "ok": true, "routines": routines }).to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "data-load-workspace-knowledge" => {
                let game_id = parsed.get("game_id").and_then(|v| v.as_str()).unwrap_or("");
                let ws_dir = parsed
                    .get("workspace_dir")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if game_id.trim().is_empty() || ws_dir.trim().is_empty() {
                    serde_json::json!({ "ok": false, "error": "game_id and workspace_dir required" })
                        .to_string()
                } else {
                    let expected_dest = match self.selected_workspace.as_deref() {
                        Some(sel_slug) => match self.mcp.read_workspace_manifest(sel_slug) {
                            Ok(sel_manifest) => Ok(Some(sel_manifest.game_id)),
                            Err(e) => Err(format!(
                                "selected workspace '{sel_slug}' manifest unavailable: {e}"
                            )),
                        },
                        None => Ok(None),
                    };
                    match expected_dest.and_then(|dest| {
                        self.sync_workspace_knowledge_transactional(
                            game_id,
                            Path::new(ws_dir),
                            dest.as_deref(),
                        )
                    }) {
                        Ok(summary) => summary.to_string(),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "data-knowledge-summary" => self.knowledge_summary_json().to_string(),
            "data-ingest-adapter-snapshot" => {
                use maelstrom_core::data_service::AdapterInternalSnapshot;

                let snap_res: Result<AdapterInternalSnapshot, String> =
                    if let Some(val) = parsed.get("snapshot") {
                        serde_json::from_value(val.clone())
                            .map_err(|e| format!("invalid snapshot payload: {e}"))
                    } else if let Some(raw) = parsed.get("snapshot_json").and_then(|v| v.as_str()) {
                        serde_json::from_str(raw).map_err(|e| format!("invalid snapshot_json: {e}"))
                    } else {
                        Err("snapshot or snapshot_json required".to_string())
                    };
                let merge_provider_slot = parsed
                    .get("merge_provider_slot")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                match snap_res.and_then(|snap| {
                    let snap_has_any_vital = snap.observed_vitals.as_ref().is_some_and(|v| {
                        v.health_ratio.is_some()
                            || v.mana_ratio.is_some()
                            || v.energy_ratio.is_some()
                    });
                    let bridge_candidate = BridgeObservedContext {
                        identity: snap.identity.clone(),
                        zone: snap.zone.clone(),
                        in_combat: snap.booleans.in_combat,
                        position: snap.position,
                    };
                    let snap_has_bridge_facts = bridge_candidate.zone.is_some()
                        || bridge_candidate.in_combat.is_some()
                        || bridge_candidate.position.is_some();
                    let res = if merge_provider_slot {
                        self.data_server.ingest_provider_patch(snap)
                    } else {
                        self.data_server.ingest_adapter_snapshot(snap)
                    }?;
                    let target_changed =
                        self.bridge_context_observation
                            .as_ref()
                            .is_some_and(|prev| {
                                (
                                    prev.identity.game_id.as_str(),
                                    prev.identity.target_pid,
                                    prev.identity.target_hwnd,
                                ) != (
                                    bridge_candidate.identity.game_id.as_str(),
                                    bridge_candidate.identity.target_pid,
                                    bridge_candidate.identity.target_hwnd,
                                )
                            });
                    if !merge_provider_slot {
                        self.bridge_context_observation =
                            (bridge_candidate.identity.provider_present && snap_has_bridge_facts)
                                .then_some(bridge_candidate);
                    } else if target_changed {
                        // A patch for a different target (including vitals-only or prompt-only
                        // patches) must always invalidate the prior target's cached bridge facts
                        // (`MIXED-TARGET-CONTEXT`).
                        self.bridge_context_observation =
                            (bridge_candidate.identity.provider_present && snap_has_bridge_facts)
                                .then_some(bridge_candidate);
                    } else if !bridge_candidate.identity.provider_present {
                        let same_provider =
                            self.bridge_context_observation
                                .as_ref()
                                .is_some_and(|prev| {
                                    prev.identity.game_id == bridge_candidate.identity.game_id
                                        && prev.identity.target_pid
                                            == bridge_candidate.identity.target_pid
                                        && prev.identity.target_hwnd
                                            == bridge_candidate.identity.target_hwnd
                                        && prev.identity.provider_id
                                            == bridge_candidate.identity.provider_id
                                });
                        let merged_absent = self
                            .data_server
                            .categorized
                            .context()
                            .observation_identity
                            .as_ref()
                            .is_none_or(|id| !id.provider_present);
                        if same_provider || merged_absent {
                            self.bridge_context_observation = None;
                        }
                    } else if snap_has_bridge_facts {
                        self.bridge_context_observation = Some(bridge_candidate);
                    }
                    let after_res = self.data_server.categorized.resources();
                    let after_has_any_vital = after_res.observed_vitals.health_ratio.is_some()
                        || after_res.observed_vitals.mana_ratio.is_some()
                        || after_res.observed_vitals.energy_ratio.is_some();
                    if !after_has_any_vital {
                        self.vitals_recorded_host_ms = None;
                    } else if snap_has_any_vital
                        && after_res
                            .observation_identity
                            .as_ref()
                            .map(|id| id.observation_id.as_str())
                            == Some(res.identity.observation_id.as_str())
                    {
                        self.vitals_recorded_host_ms = self.effective_host_ms(now_ms);
                    }
                    Ok(res)
                }) {
                    Ok(receipt) => serde_json::json!({
                        "ok": true,
                        "receipt": receipt,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "data-subscriber-readback" => {
                use maelstrom_core::data_service::{DataTopic, DataTopicMask};

                let subscriber_id = parsed
                    .get("subscriber_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let snap = self
                    .data_server
                    .categorized
                    .snapshot_filtered(DataTopicMask::from_topic(DataTopic::Context));
                match snap.build_subscriber_readback(subscriber_id) {
                    Ok(readback) => serde_json::json!({
                        "ok": true,
                        // Honest label: this command reads the current store snapshot on demand
                        // and does not prove a remote subscriber received a pushed notification.
                        "readback_mode": "on_demand_store_snapshot",
                        "readback": readback,
                        "tracked_quest": snap.context.as_ref().and_then(|c| c.tracked_quest.clone()),
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "data-snapshot" => {
                use maelstrom_core::data_service::DataTopicMask;

                let mask = parsed
                    .get("topic_mask")
                    .and_then(|v| v.as_u64())
                    .map(|m| DataTopicMask(m as u32))
                    .unwrap_or(DataTopicMask::ALL);
                let snapshot = self.data_server.categorized.snapshot_filtered(mask);
                serde_json::json!({
                    "ok": true,
                    "topic_mask": mask.0,
                    "snapshot": snapshot,
                })
                .to_string()
            }
            "shadow-ecs-tick" => {
                use maelstrom_core::multi_radix_frame::MultiRadixStateFrame;
                use maelstrom_core::native_lexicon::{
                    EmulatorBrain, GameLexiconPack, MacroPhase, ShadowEcsWorld, SpaceModel,
                    SpaceTimeTopology, TimeModel,
                };

                let Some(lexicon_json) = parsed.get("lexicon_json").and_then(|v| v.as_str()) else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "lexicon_json string required"
                    })
                    .to_string();
                };
                let pack = match GameLexiconPack::from_json(lexicon_json) {
                    Ok(p) => p,
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                };
                let mut world = match ShadowEcsWorld::from_pack(&pack) {
                    Ok(w) => w,
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                };
                if parsed
                    .get("active_exploration")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    world.macro_phase = MacroPhase::ActiveExploration;
                    world.topology = SpaceTimeTopology {
                        space: SpaceModel::FreeRoam3D,
                        time: TimeModel::RealTime,
                    };
                }
                let affordances = world.synthesize_affordances();
                let intent = EmulatorBrain::select_intent(&world, &affordances);
                let lowered = world.lower_intent_to_command(&intent, &affordances);
                let mut frame = MultiRadixStateFrame::new();
                world.project_to_multiradix(1, &affordances, &mut frame);
                serde_json::json!({
                    "ok": true,
                    "workspace_id": world.workspace_id,
                    "entity_count": world.entity_count(),
                    "affordance_count": affordances.len(),
                    "intent": intent,
                    "command_ok": lowered.is_ok(),
                    "dirty_multiradix_cells": frame.popcnt_dirty_ro_cells(),
                })
                .to_string()
            }
            "data-subscribe" => {
                use maelstrom_core::data_service::DataTopicMask;

                const MAX_PIPE_SUBSCRIBERS: usize = 32;
                let subscriber_id = parsed
                    .get("subscriber_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                let raw_mask = parsed
                    .get("topic_mask")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(DataTopicMask::ALL.0 as u64) as u32;
                let mask = DataTopicMask::from_u32(raw_mask);
                if subscriber_id.is_empty() {
                    serde_json::json!({ "ok": false, "error": "subscriber_id required" })
                        .to_string()
                } else if mask.0 == 0 {
                    serde_json::json!({ "ok": false, "error": "topic_mask must select at least one domain" })
                        .to_string()
                } else if self.pipe_subscribers.contains_key(subscriber_id) {
                    serde_json::json!({ "ok": false, "error": format!("subscriber '{subscriber_id}' already exists") })
                        .to_string()
                } else if self.pipe_subscribers.len() >= MAX_PIPE_SUBSCRIBERS {
                    serde_json::json!({ "ok": false, "error": "pipe subscriber cap reached" })
                        .to_string()
                } else {
                    let (registration_id, rx) = self.data_server.subscribe_topics_with_id(mask);
                    // Drain the synchronous subscribe baseline so subsequent `data-poll-subscriber`
                    // calls count only newly pushed deliveries.
                    let initial_seq = rx.try_recv().ok().map(|s| s.sequence).unwrap_or(0);
                    self.pipe_subscribers.insert(
                        subscriber_id.to_string(),
                        PipeSubscriberEntry {
                            registration_id,
                            mask,
                            receiver: rx,
                            peeked: None,
                        },
                    );
                    serde_json::json!({
                        "ok": true,
                        "subscriber_id": subscriber_id,
                        "topic_mask": mask.0,
                        "initial_sequence": initial_seq,
                        "active_subscribers": self.pipe_subscribers.len(),
                    })
                    .to_string()
                }
            }
            "data-poll-subscriber" => {
                const MAX_POLL_NOTIFICATIONS: usize = 64;
                let subscriber_id = parsed
                    .get("subscriber_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                let Some(entry) = self.pipe_subscribers.get_mut(subscriber_id) else {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("unknown subscriber_id '{subscriber_id}'"),
                    })
                    .to_string();
                };
                let mut notifications = Vec::new();
                while notifications.len() < MAX_POLL_NOTIFICATIONS {
                    let snap = match entry.peeked.take() {
                        Some(snap) => snap,
                        None => match entry.receiver.try_recv() {
                            Ok(snap) => snap,
                            Err(_) => break,
                        },
                    };
                    let knowledge_summary = snap.knowledge.as_ref().map(|kn| {
                        let tables = [
                            kn.world_topology_json.is_some(),
                            kn.combat_knowledge_json.is_some(),
                            kn.quest_anchors_json.is_some(),
                            kn.activity_catalog_json.is_some(),
                            kn.fishing_catalog_json.is_some(),
                            kn.pet_and_chest_catalog_json.is_some(),
                            kn.gardening_and_bazaar_catalog_json.is_some(),
                        ]
                        .iter()
                        .filter(|loaded| **loaded)
                        .count();
                        serde_json::json!({
                            "game_id": kn.game_id,
                            "revision": kn.revision,
                            "tables_loaded": tables,
                            "anchor_count": kn.anchor_count,
                        })
                    });
                    let context_summary = snap.context.as_ref().map(|ctx| {
                        serde_json::json!({
                            "revision": ctx.revision,
                            "zone": ctx.zone,
                            "observation_id": ctx.observation_identity.as_ref().map(|id| id.observation_id.as_str()),
                            "tracked_quest": ctx.tracked_quest,
                            "inventory": ctx.inventory,
                            "inventory_source": ctx.inventory_source,
                        })
                    });
                    let resources_summary = snap.resources.as_ref().map(|res| {
                        serde_json::json!({
                            "revision": res.revision,
                            "observed_vitals": res.observed_vitals,
                            "observation_id": res.observation_identity.as_ref().map(|id| id.observation_id.as_str()),
                        })
                    });
                    notifications.push(serde_json::json!({
                        "sequence": snap.sequence,
                        "topic_mask": snap.topic_mask,
                        "knowledge": knowledge_summary,
                        "context": context_summary,
                        "resources": resources_summary,
                    }));
                }
                // Check for additional queued notifications only after filling a full page,
                // retaining the peeked snapshot so the next poll delivers it first without
                // losing sequence numbers at the 64-item boundary.
                let truncated = if notifications.len() >= MAX_POLL_NOTIFICATIONS {
                    if entry.peeked.is_none() {
                        entry.peeked = entry.receiver.try_recv().ok();
                    }
                    entry.peeked.is_some()
                } else {
                    false
                };
                serde_json::json!({
                    "ok": true,
                    "subscriber_id": subscriber_id,
                    "topic_mask": entry.mask.0,
                    "delivered_count": notifications.len(),
                    "truncated": truncated,
                    "notifications": notifications,
                })
                .to_string()
            }
            "data-unsubscribe" => {
                let subscriber_id = parsed
                    .get("subscriber_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                let removed = if let Some(entry) = self.pipe_subscribers.remove(subscriber_id) {
                    let _ = self
                        .data_server
                        .unsubscribe_topic_subscriber(entry.registration_id);
                    true
                } else {
                    false
                };
                serde_json::json!({
                    "ok": removed,
                    "subscriber_id": subscriber_id,
                    "active_subscribers": self.pipe_subscribers.len(),
                })
                .to_string()
            }
            "client-build-status" | "client-build-capture-baseline" => {
                let install_root = parsed
                    .get("install_root")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let reviewed_sha = parsed
                    .get("reviewed_exe_sha256")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let exe_rel = parsed
                    .get("exe_relative_path")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty());
                if install_root.trim().is_empty() || reviewed_sha.trim().is_empty() {
                    serde_json::json!({
                        "ok": false,
                        "error": "install_root and reviewed_exe_sha256 required"
                    })
                    .to_string()
                } else {
                    // The bounded report, not the full snapshot: a real install's archive list
                    // does not fit one pipe frame.
                    let install = Path::new(install_root);
                    let baseline = crate::client_build::baseline_path(&self.data_root, install);
                    // Capture writes only under this host's data root; status reads it back.
                    let report = if cmd.as_str() == "client-build-capture-baseline" {
                        let replace = parsed
                            .get("replace")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        crate::client_build::capture_baseline(
                            install,
                            exe_rel,
                            reviewed_sha,
                            &baseline,
                            replace,
                        )
                    } else {
                        crate::client_build::read_build_status(
                            install,
                            exe_rel,
                            reviewed_sha,
                            Some(&baseline),
                        )
                    };
                    match report {
                        Ok(classification) => {
                            let slug = parsed
                                .get("slug")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.trim().is_empty())
                                .or(self.selected_workspace.as_deref())
                                .unwrap_or("w101");
                            let ledger_path = self
                                .mcp
                                .replay_db_path()
                                .map(std::path::PathBuf::from)
                                .unwrap_or_else(|| {
                                    crate::client_build::drift_ledger_path(&self.data_root)
                                });
                            let ledger_res = (|| -> Result<_, String> {
                                if let Some(parent) = ledger_path.parent() {
                                    if !parent.as_os_str().is_empty() {
                                        std::fs::create_dir_all(parent).map_err(|e| {
                                            format!(
                                                "create drift ledger dir '{}': {e}",
                                                parent.display()
                                            )
                                        })?;
                                    }
                                }
                                let store =
                                    crate::replay_index::ReplayIndexStore::open(&ledger_path)?;
                                crate::client_build::record_build_status_report_entry(
                                    &store,
                                    slug,
                                    &classification,
                                    now_ms,
                                )
                            })();
                            match ledger_res {
                                Ok(header) => serde_json::json!({
                                    "ok": true,
                                    "classification": classification,
                                    "drift_ledger_episode_id": header.episode_id,
                                    "drift_ledger_path": ledger_path.display().to_string(),
                                })
                                .to_string(),
                                Err(ledger_err) => serde_json::json!({
                                    "ok": true,
                                    "classification": classification,
                                    "drift_ledger_error": ledger_err,
                                })
                                .to_string(),
                            }
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "qualify-pack" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("")
                    .to_string();
                if slug.trim().is_empty() {
                    serde_json::json!({ "ok": false, "error": "slug required" }).to_string()
                } else {
                    let live_observe = parsed
                        .get("live_observe")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let hwnd = parsed.get("hwnd").and_then(|v| v.as_u64());
                    let process_name = parsed
                        .get("process_name")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let out_dir = parsed
                        .get("out_dir")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(std::path::PathBuf::from);
                    self.qualify_pack(
                        &slug,
                        live_observe,
                        hwnd,
                        process_name.as_deref(),
                        out_dir.as_deref(),
                        now_ms,
                    )
                }
            }
            "recording-env-import" => {
                use maelstrom_core::recording_env::{RecordedEncounterProvider, RecordingManifest};
                use std::collections::BTreeMap;

                let manifest_res: Result<RecordingManifest, String> = if let Some(m_val) =
                    parsed.get("manifest")
                {
                    serde_json::from_value(m_val.clone())
                        .map_err(|e| format!("parse manifest: {e}"))
                } else if let Some(m_path) = parsed.get("manifest_path").and_then(|v| v.as_str()) {
                    std::fs::read_to_string(m_path)
                        .map_err(|e| format!("read '{m_path}': {e}"))
                        .and_then(|raw| {
                            serde_json::from_str(&raw).map_err(|e| format!("parse '{m_path}': {e}"))
                        })
                } else {
                    Err("manifest or manifest_path required".to_string())
                };
                match manifest_res {
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    Ok(manifest) => {
                        let mut hashes: BTreeMap<String, String> = parsed
                            .get("verified_hashes")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .unwrap_or_default();
                        // With a recording directory, every asset is hashed from its bytes and a
                        // caller-supplied digest never overrides the file: otherwise a caller
                        // could echo the manifest's own digests and skip verification. An
                        // unreadable file is removed so import fails with MissingAsset.
                        let hash_source = if let Some(dir_str) =
                            parsed.get("recording_dir").and_then(|v| v.as_str())
                        {
                            let dir = Path::new(dir_str);
                            for asset in &manifest.assets {
                                // Never read outside the recording directory; import rejects
                                // the unsafe path afterwards.
                                if !maelstrom_core::recording_env::is_safe_relative_asset_path(
                                    &asset.relative_path,
                                ) {
                                    hashes.remove(&asset.asset_id);
                                    continue;
                                }
                                match std::fs::read(dir.join(&asset.relative_path)) {
                                    Ok(bytes) => {
                                        hashes.insert(
                                            asset.asset_id.clone(),
                                            maelstrom_core::virtual_patch::sha256_hex(&bytes),
                                        );
                                    }
                                    Err(_) => {
                                        hashes.remove(&asset.asset_id);
                                    }
                                }
                            }
                            "computed-from-files"
                        } else {
                            "caller-supplied"
                        };
                        match RecordedEncounterProvider::import(manifest, &hashes) {
                            Ok(provider) => {
                                let ns = provider.namespace().as_str().to_string();
                                let frames = provider.manifest().frames.len();
                                let start_ms = provider.virtual_time_ms();
                                self.recording_provider = Some(provider);
                                serde_json::json!({
                                    "ok": true,
                                    "replay_namespace": ns,
                                    "frame_count": frames,
                                    "virtual_time_ms": start_ms,
                                    "physical_dispatch_allowed": false,
                                    "hash_source": hash_source,
                                })
                                .to_string()
                            }
                            Err(e) => serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                                .to_string(),
                        }
                    }
                }
            }
            "recording-env-publish" => {
                use maelstrom_core::recording_env::ReplayProviderMode;

                let mode = match parsed
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("fused_all")
                {
                    "pixels_only" => ReplayProviderMode::PixelsOnly,
                    "ui_tree_only" => ReplayProviderMode::UiTreeOnly,
                    "telemetry_only" => ReplayProviderMode::TelemetryOnly,
                    "fused_all" => ReplayProviderMode::FusedAll,
                    other => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("unsupported replay mode '{other}'")
                        })
                        .to_string();
                    }
                };
                let Some(ref mut provider) = self.recording_provider else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "no recording provider imported"
                    })
                    .to_string();
                };
                let decision_time_ms = parsed
                    .get("decision_time_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(|| provider.virtual_time_ms());
                provider.seek(decision_time_ms);
                match provider
                    .observe_up_to(decision_time_ms, mode)
                    .map_err(|e| format!("observe_up_to({decision_time_ms}): {e:?}"))
                    .and_then(|obs| {
                        self.data_server
                            .categorized
                            .publish_recorded_observation(&obs)
                            .map(|rev| (rev, obs))
                    }) {
                    Ok((rev, obs)) => {
                        self.bridge_context_observation = None;
                        serde_json::json!({
                            "ok": true,
                            "replay_namespace": obs.replay_namespace.as_str(),
                            "context_revision": rev,
                            "virtual_time_ms": obs.clock.virtual_time_ms,
                            "modalities": obs.modalities,
                            "may_dispatch": self.data_server.categorized.governance().may_dispatch,
                        })
                        .to_string()
                    }
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "recording-env-dispatch" => {
                use maelstrom_core::recording_env::ReplayProviderMode;

                let Some(ref mut provider) = self.recording_provider else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "no recording provider imported"
                    })
                    .to_string();
                };
                let decision_time_ms = parsed
                    .get("decision_time_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(|| provider.virtual_time_ms());
                let action_id = parsed
                    .get("action_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let target_actor_id = parsed
                    .get("target_actor_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                match provider.record_virtual_dispatch(
                    decision_time_ms,
                    ReplayProviderMode::FusedAll,
                    action_id,
                    target_actor_id,
                ) {
                    Ok(receipt) => serde_json::json!({
                        "ok": true,
                        "receipt": receipt,
                    })
                    .to_string(),
                    Err(e) => {
                        serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
                    }
                }
            }
            "mpck-invoke-wasm" => {
                let mpck_path = parsed
                    .get("mpck_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let ws_dir = parsed
                    .get("workspace_dir")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let blob_id = parsed.get("blob_id").and_then(|v| v.as_str()).unwrap_or("");
                let payload = parsed.get("payload").and_then(|v| v.as_str()).unwrap_or("");
                let fuel = parsed
                    .get("fuel_budget")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50_000);
                if mpck_path.trim().is_empty()
                    || ws_dir.trim().is_empty()
                    || blob_id.trim().is_empty()
                {
                    serde_json::json!({ "ok": false, "error": "mpck_path, workspace_dir, and blob_id required" }).to_string()
                } else {
                    match crate::mpck_tools::mpck_invoke_wasm_sidecar(
                        Path::new(mpck_path),
                        Path::new(ws_dir),
                        blob_id,
                        payload.as_bytes(),
                        fuel,
                    ) {
                        Ok(out) => serde_json::json!({
                            "ok": true,
                            "blob_id": blob_id,
                            "output": String::from_utf8_lossy(&out),
                        })
                        .to_string(),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    }
                }
            }
            "resolve-menu-label" => {
                let label = parsed.get("label").and_then(|v| v.as_str()).unwrap_or("");
                let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let bgra_opt: Option<(Vec<u8>, u32, u32)> =
                    if let Some(arr) = parsed.get("bgra").and_then(|v| v.as_array()) {
                        Some((
                            arr.iter()
                                .filter_map(|n| n.as_u64().map(|b| b as u8))
                                .collect(),
                            width,
                            height,
                        ))
                    } else {
                        #[cfg(windows)]
                        {
                            self.wgc_capturer.as_ref().and_then(|cap| {
                                cap.grab_fresh_frame_with_timeout(1_500)
                                    .ok()
                                    .and_then(|(f, _)| f.map(|fr| (fr.bgra, fr.width, fr.height)))
                            })
                        }
                        #[cfg(not(windows))]
                        {
                            None
                        }
                    };
                let Some((bgra, fw, fh)) = bgra_opt else {
                    return serde_json::json!({ "ok": false, "error": "missing-frame" })
                        .to_string();
                };
                match crate::calibration_runner::resolve_menu_label_frame_center(
                    &bgra, fw, fh, label,
                ) {
                    Ok(center) => serde_json::json!({
                        "ok": true,
                        "label": label,
                        "center_px": center,
                    })
                    .to_string(),
                    Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
                }
            }
            "host-reload" => {
                if self.lease.is_some() {
                    return serde_json::json!({
                        "ok": false,
                        "error": "refusing-host-reload-while-input-lease-held"
                    })
                    .to_string();
                }
                if !self.live_actuator.is_clean() || self.recovery_notice_exists() {
                    return serde_json::json!({
                        "ok": false,
                        "error": "refusing-host-reload-while-actuator-dirty-or-recovery-latched"
                    })
                    .to_string();
                }
                let source_exe = parsed
                    .get("source_exe")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if source_exe.trim().is_empty() {
                    return serde_json::json!({ "ok": false, "error": "missing-source_exe" })
                        .to_string();
                }
                let expected_sha = parsed.get("expected_sha256").and_then(|v| v.as_str());
                let shadow_dir = parsed
                    .get("shadow_dir")
                    .and_then(|v| v.as_str())
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| self.data_root.join("shadow-bin"));
                match crate::tray_host::stage_verified_shadow_runner(
                    Path::new(source_exe),
                    &shadow_dir,
                    expected_sha,
                ) {
                    Ok(receipt) => {
                        let _ = self
                            .scheduler
                            .record_lightweight_tick(self.step_counter, now_ms);
                        serde_json::json!({
                            "ok": true,
                            "receipt": receipt,
                            "persisted_step_counter": self.step_counter,
                        })
                        .to_string()
                    }
                    Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
                }
            }
            "override-actuate" => {
                if self.stopped || self.paused || self.lease.is_none() {
                    return serde_json::json!({ "ok": false, "error": "host-not-leased-or-paused" })
                        .to_string();
                }
                if self.ll_latched() {
                    return serde_json::json!({
                        "ok": false,
                        "error": "ll-hook-takeover-or-hard-stop"
                    })
                    .to_string();
                }
                let hwnd = parsed
                    .get("hwnd")
                    .and_then(|v| v.as_u64())
                    .or(self.connected_hwnd)
                    .unwrap_or(0);
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("");
                let action_id = parsed
                    .get("action_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let dry_run = parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let hold_ms = parsed
                    .get("hold_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                    .min(2_000);
                let manifest = if let Some(raw) = parsed
                    .get("manifest_json")
                    .and_then(|v| v.as_str())
                    .filter(|_| dry_run)
                {
                    match maelstrom_core::adapter_manifest::AdapterManifest::from_json(raw) {
                        Ok(m) => m,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": format!("{e:?}") })
                                .to_string()
                        }
                    }
                } else {
                    match self.mcp.read_workspace_manifest(slug) {
                        Ok(m) => m,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    }
                };
                let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
                    self.lease_generation.max(1),
                    "rust-job-deck-host-override",
                    now_ms,
                    5_000,
                );
                let res = if dry_run {
                    let mock =
                        std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
                    mock.set_foreground(Some(hwnd.max(1)));
                    let act = crate::safe_input_actuator::FailSafeInputActuator::new_with_backend(
                        mock,
                        crate::safe_input_actuator::SafeActuatorConfig {
                            min_sleep_clamp_ms: 0,
                            ..Default::default()
                        },
                    );
                    let tick = std::sync::atomic::AtomicU64::new(now_ms);
                    act.dispatch_manifest_action_for_mode_with_hold(
                        &manifest,
                        action_id,
                        maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
                        hwnd.max(1),
                        &lease_tok,
                        now_ms,
                        hold_ms,
                        || tick.fetch_add(10, std::sync::atomic::Ordering::Relaxed),
                        || false,
                    )
                } else {
                    if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                        return serde_json::json!({ "ok": false, "error": err }).to_string();
                    }
                    if let Some(ref clock) = self.host_clock_ms {
                        self.live_actuator
                            .dispatch_manifest_action_for_mode_with_hold(
                                &manifest,
                                action_id,
                                maelstrom_core::onboard_packet::OnboardPermissionMode::Calibrate,
                                hwnd,
                                &lease_tok,
                                now_ms,
                                hold_ms,
                                || clock(),
                                || self.stopped || self.paused || self.ll_latched(),
                            )
                    } else {
                        self.live_actuator
                            .dispatch_verified_manifest_action(
                                &manifest, action_id, hwnd, &lease_tok, now_ms,
                            )
                            .map(|()| 0)
                    }
                };
                match res {
                    Ok(held_ms) => {
                        let _ = crate::audit_chain::append_chained_event(
                            &self.data_root.join("calibration.audit.jsonl"),
                            &format!("tick_ms:{now_ms}"),
                            "operator.manual_override",
                            serde_json::json!({
                                "provenance": "manual_override",
                                "action_id": action_id,
                                "dry_run": dry_run,
                                "held_ms": held_ms,
                            }),
                        );
                        serde_json::json!({
                            "ok": true,
                            "provenance": "manual_override",
                            "counted_for_calibration": false,
                            "action_id": action_id,
                            "dry_run": dry_run,
                            "held_ms": held_ms,
                        })
                        .to_string()
                    }
                    Err(e) => {
                        serde_json::json!({ "ok": false, "error": format!("{e:?}") }).to_string()
                    }
                }
            }
            // Marionette pre-context: from the attached window's own executable, find the
            // install, compile what its files say about every creature, and write it into the
            // workspace (`entities.json` + lexicon archetypes). Read-only toward the game.
            "compile-codex" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .unwrap_or("minecraft");
                let hwnd = parsed.get("hwnd").and_then(|v| v.as_u64());
                let Some(games_dir) = self.mcp.games_dir().map(|p| p.to_path_buf()) else {
                    return serde_json::json!({ "ok": false, "error": "games_dir not bound" })
                        .to_string();
                };
                if slug.is_empty()
                    || !slug
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    return serde_json::json!({ "ok": false, "error": "slug must be one path component" })
                        .to_string();
                }
                match crate::bedrock_codex::compile_into_workspace(
                    hwnd,
                    None,
                    &games_dir.join(slug),
                ) {
                    Ok(v) => v.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            // Marionette memory search (owner grant 2026-12-09): find where the client keeps
            // the position the screen shows. `op`: "first" scans all writable memory for the
            // on-screen position, "next" keeps only addresses still matching after a move,
            // "show" lists candidates with their current values. Read-only; refused when
            // Stage-0 anti-cheat detection does not allow Detent 2.
            "mem-scan" => {
                #[cfg(windows)]
                {
                    self.handle_mem_scan(&parsed)
                }
                #[cfg(not(windows))]
                {
                    serde_json::json!({ "ok": false, "error": "mem-scan needs Windows" })
                        .to_string()
                }
            }
            "run-card" => self.handle_run_card_trial(&parsed, now_ms),
            "run-curriculum" => self.handle_run_curriculum(&parsed, now_ms),
            "autocalibrate-step" => {
                use maelstrom_core::engine_profiler::OnboardingFsm;
                use maelstrom_core::onboard_packet::OnboardPermissionMode;

                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("unknown")
                    .to_string();
                if self
                    .onboarding_fsm
                    .as_ref()
                    .is_none_or(|f| f.workspace_slug != slug)
                {
                    self.onboarding_fsm = Some(OnboardingFsm::new(slug));
                }
                let Some(ref mut fsm) = self.onboarding_fsm else {
                    return serde_json::json!({ "ok": false, "error": "fsm-init-failed" })
                        .to_string();
                };

                let action = parsed
                    .get("phase")
                    .and_then(|v| v.as_str())
                    .unwrap_or("status");
                match action {
                    "cold_disk_recon" => {
                        let entries_owned: Vec<String> = parsed
                            .get("entries")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let refs: Vec<&str> = entries_owned.iter().map(String::as_str).collect();
                        let req_detent = parsed
                            .get("requested_detent")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(1) as u8;
                        let ac = fsm.complete_cold_disk_recon(&refs, req_detent);
                        serde_json::json!({
                            "ok": true,
                            "stage": fsm.stage,
                            "anticheat": ac,
                            "max_allowed_detent": fsm.max_allowed_detent,
                        })
                        .to_string()
                    }
                    "envelope_handshake" => {
                        let wgc_ok = parsed
                            .get("wgc_healthy")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        match fsm.complete_envelope_handshake(wgc_ok) {
                            Ok(st) => serde_json::json!({ "ok": true, "stage": st }).to_string(),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    }
                    "bootstrap_font" => {
                        let width =
                            parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let height =
                            parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let fg_min = parsed
                            .get("fg_min_luma")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(180) as u8;
                        let bgra: Vec<u8> = parsed
                            .get("bgra")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|n| n.as_u64().map(|b| b as u8))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let shadow =
                            crate::font_bootstrap::detect_drop_shadow_scale(&bgra, width, height);
                        match crate::font_bootstrap::segment_line_glyphs(
                            &bgra, width, height, fg_min,
                        ) {
                            Ok(glyphs) => {
                                // The shared, validated glyph matcher (position_hud).
                                let mut font = crate::position_hud::PositionFont::default();
                                let learned = parsed
                                    .get("verified_word")
                                    .and_then(|v| v.as_str())
                                    .filter(|w| font.learn_glyphs(&glyphs, w))
                                    .map_or(0, |_| font.glyphs.len());
                                serde_json::json!({
                                    "ok": true,
                                    "shadow_estimate": shadow,
                                    "segmented_glyphs": glyphs.len(),
                                    "learned_templates": learned,
                                })
                                .to_string()
                            }
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    }
                    "enter_somatic" => {
                        let mode_raw = parsed
                            .get("mode")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Observe");
                        let perm = match OnboardPermissionMode::parse_str(mode_raw) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        };
                        let spawned = parsed
                            .get("embodied_spawn_confirmed")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let confirmed = parsed
                            .get("operator_confirmed_move")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let threat = parsed
                            .get("threat_pressure_permille")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u16;
                        match fsm.try_enter_somatic_calibration(perm, spawned, confirmed, threat) {
                            Ok(st) => serde_json::json!({ "ok": true, "stage": st }).to_string(),
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    }
                    "evaluate_somatic_frames" => {
                        let mode_raw = parsed
                            .get("mode")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Calibrate");
                        let perm = match OnboardPermissionMode::parse_str(mode_raw) {
                            Ok(m) => m,
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        };
                        let width =
                            parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let height =
                            parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let dx_counts = parsed
                            .get("mouse_dx_counts")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(80) as i32;
                        let tether = parsed
                            .get("tether_radius_cm")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(1600) as u32;
                        let before: Vec<u8> = parsed
                            .get("before_bgra")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|n| n.as_u64().map(|b| b as u8))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let after: Vec<u8> = parsed
                            .get("after_bgra")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|n| n.as_u64().map(|b| b as u8))
                                    .collect()
                            })
                            .unwrap_or_default();
                        match crate::autocalibrate::evaluate_somatic_calibration_frames(
                            fsm,
                            perm,
                            &crate::autocalibrate::SomaticCalibrationFrames {
                                before_look_bgra: &before,
                                after_look_bgra: &after,
                                after_lateral_key_bgra: None,
                                width,
                                height,
                                mouse_dx_counts: dx_counts,
                                assumed_hfov_rad: std::f64::consts::FRAC_PI_2,
                                rmb_held_for_orbit: parsed
                                    .get("rmb_held")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false),
                                min_reliable_tap_ms: parsed
                                    .get("min_reliable_tap_ms")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(75),
                                stopping_slip_ratio: parsed
                                    .get("stopping_slip_ratio")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.05),
                            },
                            tether,
                        ) {
                            Ok(outcome) => {
                                serde_json::json!({ "ok": true, "outcome": outcome }).to_string()
                            }
                            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                        }
                    }
                    _ => serde_json::json!({ "ok": true, "fsm": fsm }).to_string(),
                }
            }
            "sqcf-generate" => {
                let default_fsm = maelstrom_core::engine_profiler::OnboardingFsm::new(
                    self.selected_workspace.as_deref().unwrap_or("unselected"),
                );
                let fsm_ref = self.onboarding_fsm.as_ref().unwrap_or(&default_fsm);
                let sha = parsed
                    .get("exe_sha256")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unverified");
                let hud_n = parsed
                    .get("hud_widget_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as usize;
                let glyph_n = parsed
                    .get("glyph_cluster_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as usize;
                let clean = self.live_actuator.is_clean() && !self.recovery_notice_exists();
                let markdown = crate::autocalibrate::generate_sqcf_markdown(
                    fsm_ref, sha, hud_n, glyph_n, clean,
                );
                serde_json::json!({
                    "ok": true,
                    "cleanup_verified": clean,
                    "sqcf_markdown": markdown,
                })
                .to_string()
            }
            "gamer-governor-eval" => {
                use maelstrom_core::gamer_cognition::{
                    compute_agency_discrepancy, evaluate_homeostatic_governor,
                    evaluate_time_to_failure_triage, IntentAllocation, ValenceState,
                };
                let ttf_ms = parsed
                    .get("ttf_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5_000) as u32;
                let ttr_ms = parsed.get("ttr_ms").and_then(|v| v.as_u64()).unwrap_or(500) as u32;
                let entropy = parsed
                    .get("positional_entropy_norm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.1) as f32;
                let cmd_speed = parsed
                    .get("commanded_speed_norm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                let obs_motion = parsed
                    .get("observed_motion_norm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                let focused = parsed
                    .get("window_focused")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);

                let (tier, triage_pain) = evaluate_time_to_failure_triage(ttf_ms, ttr_ms, entropy);
                let discrepancy = compute_agency_discrepancy(cmd_speed, obs_motion, focused);
                let intent: IntentAllocation = parsed
                    .get("intent")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let valence = ValenceState {
                    pain_level: parsed
                        .get("pain_level")
                        .and_then(|v| v.as_f64())
                        .map(|p| (p as f32).max(triage_pain))
                        .unwrap_or(triage_pain),
                    award_momentum: parsed
                        .get("award_momentum")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.2) as f32,
                    epistemic_uncertainty: parsed
                        .get("epistemic_uncertainty")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.2) as f32,
                };
                let gov = evaluate_homeostatic_governor(intent, valence, discrepancy);
                serde_json::json!({
                    "ok": true,
                    "survival_tier": tier,
                    "agency_discrepancy": discrepancy,
                    "governor": gov,
                })
                .to_string()
            }
            "markov-troubleshoot-eval" => {
                use maelstrom_core::markov_troubleshooter::CanonicalStateKey;

                if parsed
                    .get("decay_phase_shift")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    self.markov_brain.decay_for_phase_shift();
                }
                if let Some(obs) = parsed.get("observe") {
                    let from = CanonicalStateKey(
                        obs.get("from_state").and_then(|v| v.as_u64()).unwrap_or(0),
                    );
                    let to = CanonicalStateKey(
                        obs.get("to_state").and_then(|v| v.as_u64()).unwrap_or(0),
                    );
                    let aff = obs
                        .get("affordance_id")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1) as u16;
                    let ticks = obs
                        .get("duration_ticks")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1) as u16;
                    let pain = obs.get("pain_q16").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
                    let award = obs.get("award_q16").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
                    let bimodal = self
                        .markov_brain
                        .observe_transition(from, aff, to, ticks, pain, award);
                    return serde_json::json!({
                        "ok": true,
                        "edge_count": self.markov_brain.edge_count(),
                        "bimodal_split_recommended": bimodal,
                    })
                    .to_string();
                }

                let cur = CanonicalStateKey(
                    parsed
                        .get("current_state")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                );
                let legal: Vec<u16> = parsed
                    .get("legal_affordances")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|n| n.as_u64().map(|x| x as u16))
                            .collect()
                    })
                    .unwrap_or_default();
                let horizon = parsed
                    .get("horizon_steps")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(4) as u8;
                let caution = parsed
                    .get("caution_threshold_scale")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                let diag = self.markov_brain.diagnose_node(cur, horizon);
                let verdict = self
                    .markov_brain
                    .evaluate_verdict(cur, &legal, horizon, caution);
                serde_json::json!({
                    "ok": true,
                    "edge_count": self.markov_brain.edge_count(),
                    "node_diagnostic": diag,
                    "verdict": verdict,
                })
                .to_string()
            }
            "focus-mux-eval" => {
                use maelstrom_core::focus_mux::{
                    should_intercept_glass_point, FocusMuxConfig, FocusMuxStateMachine,
                    MembranePermeability, SavedHumanContext,
                };
                let mut mux = FocusMuxStateMachine::new(FocusMuxConfig {
                    prefer_focusless_bridge: parsed
                        .get("prefer_focusless_bridge")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    human_quiet_threshold_ms: parsed
                        .get("human_quiet_threshold_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(3_000),
                    max_burst_window_ms: parsed
                        .get("max_burst_window_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(45),
                });
                let perm: MembranePermeability = parsed
                    .get("permeability")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(MembranePermeability::PassThroughAr);
                let in_widget = parsed
                    .get("in_widget_bounds")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let alt_shift = parsed
                    .get("alt_shift_held")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let intercept = should_intercept_glass_point(perm, in_widget, alt_shift);
                let last_hid_ms = parsed
                    .get("last_human_hid_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let vigem = parsed
                    .get("supports_vigem_gamepad")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let bg_msg = parsed
                    .get("supports_background_window_msg")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let ctx = SavedHumanContext {
                    human_hwnd: parsed
                        .get("human_hwnd")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0x1001),
                    caret_x: 0,
                    caret_y: 0,
                    cursor_x: 0,
                    cursor_y: 0,
                    saved_at_ms: now_ms,
                };
                let verdict = mux.try_begin_target_burst(now_ms, last_hid_ms, ctx, vigem, bg_msg);
                serde_json::json!({
                    "ok": true,
                    "glass_intercept": intercept,
                    "verdict": verdict,
                })
                .to_string()
            }
            "steward-route-eval" => {
                let endpoints: Vec<crate::steward_provider::IntelligenceEndpointSpec> = parsed
                    .get("endpoints")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let avail_vram = parsed
                    .get("available_vram_mib")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(self.hardware_profile.dedicated_vram_mib);
                let reserved_vram = parsed
                    .get("game_reserved_vram_mib")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(3_072);
                let route = crate::steward_provider::route_steward_endpoint(
                    &endpoints,
                    self.egress_policy,
                    avail_vram,
                    reserved_vram,
                );
                let refusal = parsed
                    .get("sample_raw_response")
                    .and_then(|v| v.as_str())
                    .and_then(|raw| {
                        let code = parsed
                            .get("sample_http_status")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(200) as u16;
                        crate::steward_provider::detect_refusal_trap(code, raw)
                    });
                serde_json::json!({
                    "ok": true,
                    "egress_policy": self.egress_policy,
                    "route": route,
                    "refusal_trap": refusal,
                })
                .to_string()
            }
            "refinery-distill-segment" => {
                let spans: Vec<maelstrom_core::metabolic_refinery::ExpiredSegmentSpan> = parsed
                    .get("spans")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let prior_ewma = parsed
                    .get("prior_reaction_ewma_ms")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(215.0) as f32;
                let yield_rep = maelstrom_core::metabolic_refinery::distill_expired_ring_segments(
                    &spans, prior_ewma,
                );
                serde_json::json!({
                    "ok": true,
                    "yield": yield_rep,
                })
                .to_string()
            }
            "digital-twin-eval" => {
                let twin: maelstrom_core::digital_twin::DigitalTwinProfile = parsed
                    .get("profile")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let ecc = parsed
                    .get("peripheral_eccentricity_norm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                let audio_spike = parsed
                    .get("audio_transient_spike")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let pred_act = parsed
                    .get("predicted_action_id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1) as u16;
                let obs_act = parsed
                    .get("observed_human_action_id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(pred_act as u64) as u16;
                let delay_ms = twin.effective_reaction_delay_ms(ecc, audio_spike);
                let obs_delay = parsed
                    .get("observed_human_delay_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(delay_ms as u64) as u32;
                let div = maelstrom_core::digital_twin::evaluate_shadow_twin_divergence(
                    &twin, pred_act, obs_act, delay_ms, obs_delay,
                );
                serde_json::json!({
                    "ok": true,
                    "effective_reaction_delay_ms": delay_ms,
                    "divergence": div,
                })
                .to_string()
            }
            "epigenetic-trait-eval" => {
                let traits: Vec<maelstrom_core::epigenetic_traits::TraitArtifact> = parsed
                    .get("traits")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let min_inv = parsed
                    .get("min_invocations")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10);
                let min_fit = parsed
                    .get("min_fitness")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.45) as f32;
                let (survivors, evicted) =
                    maelstrom_core::epigenetic_traits::prune_low_fitness_traits(
                        &traits, min_inv, min_fit,
                    );
                serde_json::json!({
                    "ok": true,
                    "surviving_count": survivors.len(),
                    "evicted_ids": evicted,
                })
                .to_string()
            }
            "remote-gateway-authorize" => {
                let bind_ip = parsed
                    .get("bind_ip")
                    .and_then(|v| v.as_str())
                    .unwrap_or("127.0.0.1");
                let has_tls = parsed
                    .get("has_tls_or_tailscale")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let bind_res =
                    crate::remote_gateway::validate_gateway_bind_address(bind_ip, has_tls);
                let tokens: Vec<crate::remote_gateway::PairedDeviceToken> = parsed
                    .get("paired_tokens")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let secret = parsed
                    .get("bearer_secret")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let target_cmd = parsed
                    .get("target_command")
                    .and_then(|v| v.as_str())
                    .unwrap_or("status");
                let takeover = self
                    .ll_hook_state
                    .human_takeover
                    .load(std::sync::atomic::Ordering::Acquire);
                let hard_stop = self.stopped
                    || self
                        .ll_hook_state
                        .hard_stop
                        .load(std::sync::atomic::Ordering::Acquire);
                let auth_res = crate::remote_gateway::authorize_remote_gateway_command(
                    &tokens, secret, target_cmd, now_ms, takeover, hard_stop,
                );
                match (bind_res, auth_res) {
                    (Ok(bv), Ok(priv_lvl)) => serde_json::json!({
                        "ok": true,
                        "bind_verdict": bv,
                        "granted_privilege": priv_lvl,
                    })
                    .to_string(),
                    (Err(e), _) | (_, Err(e)) => {
                        serde_json::json!({ "ok": false, "error": e }).to_string()
                    }
                }
            }
            "wasd-modulate-step" => {
                use maelstrom_core::engine_profiler::ControlTopology;
                use maelstrom_core::wasd_modulator::{
                    split_heading_for_topology, PaceGear, PlanarMoveIntent, VectorModulatorConfig,
                };

                if parsed
                    .get("reset")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    let (edges, edge_len) = self.wasd_modulator.reset();
                    self.emergency_release_live_inputs();
                    return serde_json::json!({
                        "ok": true,
                        "reset": true,
                        "chord": self.wasd_modulator.last_chord(),
                        "edges": &edges[..edge_len],
                    })
                    .to_string();
                }

                if let Some(nudge) = parsed.get("nudge_understeer") {
                    let oct = nudge.get("octant").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let band = nudge
                        .get("speed_band")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1) as usize;
                    let permille = nudge
                        .get("understeer_permille")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0) as i16;
                    self.directional_bias
                        .nudge_from_understeer(oct, band, permille);
                }

                let gear: PaceGear = parsed
                    .get("pace_gear")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let cfg: VectorModulatorConfig = parsed
                    .get("config")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let dither = parsed
                    .get("dither_q15")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i16;

                let (gaze_yaw_delta_rad, intent) =
                    if let Some(h_err) = parsed.get("heading_error_rad").and_then(|v| v.as_f64()) {
                        let topology: ControlTopology = parsed
                            .get("topology")
                            .and_then(|v| serde_json::from_value(v.clone()).ok())
                            .unwrap_or(ControlTopology::FirstOrThirdPersonGazeLock);
                        let throttle = parsed
                            .get("throttle_norm")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(1.0) as f32;
                        let lat_off = parsed
                            .get("lateral_offset_norm")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0) as f32;
                        let deadband = parsed
                            .get("foveal_deadband_rad")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0785) as f32;
                        let locked = parsed
                            .get("combat_target_lock")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let split = split_heading_for_topology(
                            topology,
                            h_err as f32,
                            throttle,
                            lat_off,
                            deadband,
                            locked,
                            gear,
                        );
                        (split.gaze_yaw_delta_rad, split.planar_intent)
                    } else {
                        let sx = parsed
                            .get("strafe_x_q15")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0) as i16;
                        let fy = parsed
                            .get("forward_y_q15")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0) as i16;
                        (
                            0.0_f32,
                            PlanarMoveIntent {
                                strafe_x_q15: sx,
                                forward_y_q15: fy,
                                pace_gear: gear,
                            },
                        )
                    };

                let prev_chord = self.wasd_modulator.last_chord();
                let next_chord = self.wasd_modulator.step_with_bias(
                    intent,
                    &cfg,
                    Some(&self.directional_bias),
                    dither,
                );
                let (edges, edge_len) = next_chord.diff_edges_from(prev_chord);
                let (stick_lx, stick_ly) = intent.to_gamepad_left_stick_i16();
                let dry_run = parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);

                if !dry_run {
                    if self.stopped || self.paused || self.lease.is_none() || self.ll_latched() {
                        let _ = self.wasd_modulator.reset();
                        self.emergency_release_live_inputs();
                        return serde_json::json!({
                            "ok": false,
                            "error": "host-not-leased-or-halted-for-live-wasd"
                        })
                        .to_string();
                    }
                    let hwnd = parsed
                        .get("hwnd")
                        .and_then(|v| v.as_u64())
                        .or(self.connected_hwnd)
                        .unwrap_or(0);
                    let slug = parsed
                        .get("slug")
                        .and_then(|v| v.as_str())
                        .or(self.selected_workspace.as_deref())
                        .unwrap_or("");
                    let manifest = match self.mcp.read_workspace_manifest(slug) {
                        Ok(m) => m,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    };
                    if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                        let _ = self.wasd_modulator.reset();
                        self.emergency_release_live_inputs();
                        return serde_json::json!({ "ok": false, "error": err }).to_string();
                    }
                    let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
                        self.lease_generation.max(1),
                        "rust-job-deck-host-wasd-modulator",
                        now_ms,
                        5_000,
                    );
                    if let Err(err) = self.live_actuator.dispatch_wasd_chord_edges_with_lease(
                        hwnd,
                        &edges[..edge_len],
                        &lease_tok,
                        now_ms,
                    ) {
                        let _ = self.wasd_modulator.reset();
                        return serde_json::json!({ "ok": false, "error": format!("{err:?}") })
                            .to_string();
                    }
                }

                serde_json::json!({
                    "ok": true,
                    "dry_run": dry_run,
                    "gaze_yaw_delta_rad": gaze_yaw_delta_rad,
                    "gamepad_left_stick": [stick_lx, stick_ly],
                    "chord": next_chord,
                    "edges": &edges[..edge_len],
                })
                .to_string()
            }
            // One measured step with durable phase receipts (`measured_step`, P-35). Positions
            // come from this host's `read-position`, input from its `actuate-manifest-action`,
            // so the lease, focus, countdown and resume gates all apply. `receipts_path` is
            // required: the host keeps no data root of its own.
            "measured-step" => {
                let Some(path) = parsed.get("receipts_path").and_then(|v| v.as_str()) else {
                    return serde_json::json!({ "ok": false, "error": "receipts_path required" })
                        .to_string();
                };
                let Some(step_id) = parsed.get("step_id").and_then(|v| v.as_str()) else {
                    return serde_json::json!({ "ok": false, "error": "step_id required" })
                        .to_string();
                };
                // Without a lease the dispatch would be refused after `dispatch_begin` is on
                // disk, leaving a fault for a step that could never send input. Refuse first.
                if self.lease.is_none() || self.stopped || self.paused {
                    return serde_json::json!({
                        "ok": false,
                        "error": "measured-step needs a held lease and a running host; nothing written"
                    })
                    .to_string();
                }
                let step_id = step_id.to_string();
                let log = crate::measured_step::StepReceiptLog::new(path);
                let action_id = parsed
                    .get("action_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("MoveForward")
                    .to_string();
                let hold_ms = parsed
                    .get("hold_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(crate::measured_step::MAX_STEP_HOLD_MS);
                let evidence = parsed
                    .get("evidence_dir")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let mut actuate = serde_json::json!({
                    "command": "actuate-manifest-action", "action_id": action_id, "dry_run": false,
                });
                for k in ["slug", "hwnd", "wait_for_focus_ms", "resume"] {
                    if let Some(v) = parsed.get(k) {
                        actuate[k] = v.clone();
                    }
                }
                let host = std::cell::RefCell::new(&mut *self);
                let reads = std::cell::Cell::new(0u32);
                let read = || -> Result<Option<[i32; 3]>, String> {
                    let mut req = serde_json::json!({ "command": "read-position" });
                    if let Some(ref dir) = evidence {
                        req["evidence_dir"] =
                            serde_json::json!(format!("{dir}/read_{}", reads.get()));
                    }
                    reads.set(reads.get() + 1);
                    let out: serde_json::Value =
                        serde_json::from_str(&host.borrow().handle_read_position(&req))
                            .map_err(|e| e.to_string())?;
                    if out.get("ok") != Some(&serde_json::json!(true)) {
                        return Err(out["error"]
                            .as_str()
                            .unwrap_or("read-position failed")
                            .into());
                    }
                    Ok(serde_json::from_value(out["xyz"].clone()).ok())
                };
                let dispatch = |h: u64| -> Result<crate::measured_step::StepDispatch, String> {
                    let mut req = actuate.clone();
                    req["hold_ms"] = serde_json::json!(h);
                    let mut hst = host.borrow_mut();
                    let out: serde_json::Value =
                        serde_json::from_str(&hst.handle_actuate_manifest_action(&req, now_ms))
                            .map_err(|e| e.to_string())?;
                    if out.get("ok") != Some(&serde_json::json!(true)) {
                        return Err(out["error"].as_str().unwrap_or("dispatch failed").into());
                    }
                    Ok(crate::measured_step::StepDispatch {
                        held_ms: out["held_ms"].as_u64().unwrap_or(0),
                        released_clean: hst.live_actuator.is_clean(),
                    })
                };
                let clock = || host.borrow().host_clock_ms.as_ref().map_or(now_ms, |c| c());
                match crate::measured_step::run_measured_step(
                    &log, &step_id, &action_id, hold_ms, read, dispatch, clock,
                ) {
                    Ok(v) => v.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            // The game's own on-screen coordinates from two fresh host frames (P-35's "two
            // fresh, consistent observations"). Zero input. `xyz` is set only when both frames
            // read and agree; a disagreement or an unread frame is `null`, never a pick.
            "read-position" => self.handle_read_position(&parsed),
            "probe-hud-phase" => {
                use crate::adapter_sensors::{
                    detect_phase_references, evaluate_manifest_sensors, parse_hud_calib_rois,
                    slot_row_evidence_bgra,
                };
                use crate::hud_scale::{detect_hud_scale, DEFAULT_SCALES};

                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("minecraft");
                let Some(games_dir) = self.mcp.games_dir() else {
                    return serde_json::json!({ "ok": false, "error": "games_dir not bound" })
                        .to_string();
                };
                let pack_dir = games_dir.join(slug);
                let manifest = match self.mcp.read_workspace_manifest(slug) {
                    Ok(m) => m,
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                };
                let calib = match std::fs::read_to_string(pack_dir.join("hud-calib.json")) {
                    Ok(c) => c,
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("read hud-calib.json: {e}")
                        })
                        .to_string()
                    }
                };
                let inline_w = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let inline_h = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let frame_opt: Option<(Vec<u8>, u32, u32)> =
                    if let Some(arr) = parsed.get("bgra").and_then(|v| v.as_array()) {
                        Some((
                            arr.iter()
                                .filter_map(|n| n.as_u64().map(|b| b as u8))
                                .collect(),
                            inline_w,
                            inline_h,
                        ))
                    } else {
                        #[cfg(windows)]
                        {
                            self.wgc_capturer.as_ref().and_then(|cap| {
                                cap.grab_fresh_frame_with_timeout(2_000)
                                    .ok()
                                    .and_then(|(f, _)| f.map(|fr| (fr.bgra, fr.width, fr.height)))
                            })
                        }
                        #[cfg(not(windows))]
                        {
                            None
                        }
                    };
                let Some((bgra, w, h)) = frame_opt else {
                    return serde_json::json!({ "ok": false, "error": "missing-frame" })
                        .to_string();
                };
                let explicit_scale = parsed
                    .get("ui_scale")
                    .and_then(|v| v.as_u64())
                    .map(|s| s as u32);
                let detected = match explicit_scale {
                    Some(_) => None,
                    None => match detect_hud_scale(&calib, &bgra, w, h, DEFAULT_SCALES) {
                        Ok(d) => d,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    },
                };
                let rois = match &detected {
                    Some(d) => d.rois.clone(),
                    None => match parse_hud_calib_rois(&calib, w, h, explicit_scale) {
                        Ok(r) => r,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    },
                };
                let hotbar = rois
                    .get("hud.hotbar")
                    .map(|r| slot_row_evidence_bgra(&bgra, w, h, *r, 9).ok());
                let readings = evaluate_manifest_sensors(&manifest, &rois, &bgra, w, h);
                serde_json::json!({
                    "ok": true,
                    "width": w,
                    "height": h,
                    "ui_scale_detected": detected.as_ref().map(|d| d.ui_scale),
                    "hotbar_evidence": hotbar,
                    "phase_references": detect_phase_references(&rois, &bgra, w, h, 0),
                    "readings": readings,
                })
                .to_string()
            }
            "probe-visual-invariant" => {
                let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let alpha = parsed.get("alpha").and_then(|v| v.as_f64()).unwrap_or(0.35);
                let frames_owned: Vec<Vec<u8>> = parsed
                    .get("frames_bgra")
                    .and_then(|v| v.as_array())
                    .map(|burst| {
                        burst
                            .iter()
                            .filter_map(|f| {
                                f.as_array().map(|px| {
                                    px.iter()
                                        .filter_map(|n| n.as_u64().map(|b| b as u8))
                                        .collect::<Vec<u8>>()
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let refs: Vec<&[u8]> = frames_owned.iter().map(Vec::as_slice).collect();
                match crate::calibration_runner::evaluate_stacked_invariant_exposure(
                    &refs, width, height, alpha,
                ) {
                    Ok(report) => serde_json::json!({
                        "ok": true,
                        "report": report,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "probe-key-encoding" => {
                let width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let before: Vec<u8> = parsed
                    .get("before_bgra")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|n| n.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_default();
                let after: Vec<u8> = parsed
                    .get("after_bgra")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|n| n.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_default();
                match crate::calibration_runner::hotbar_selection_diff_bgra(
                    &before, &after, width, height,
                ) {
                    Ok(diff) => serde_json::json!({
                        "ok": true,
                        "hotbar_diff": diff,
                        "selection_moved": diff >= 2.5,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "menu-hop" => {
                let label = parsed.get("label").and_then(|v| v.as_str()).unwrap_or("");
                let stack: Vec<String> = parsed
                    .get("stack")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let expect_labels: Vec<String> = parsed
                    .get("expect_labels")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let gone_labels: Vec<String> = parsed
                    .get("gone_labels")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let dry_run = parsed
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if crate::calibration_runner::is_prohibited_menu_label(label) {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("menu label '{label}' is blocked by keep_out safety floor")
                    })
                    .to_string();
                }
                let mut width = parsed.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let mut height = parsed.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let mut before: Vec<u8> = parsed
                    .get("before_bgra")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|n| n.as_u64().map(|b| b as u8))
                            .collect()
                    })
                    .unwrap_or_default();
                // No frame sent: use the host's own fresh frame. A pipe client cannot fetch frame
                // bytes from the host, so without this a live hop could never be resolved.
                let mut host_frames = false;
                #[cfg(windows)]
                if before.is_empty() && parsed.get("resolved_center_px").is_none() {
                    if let Some(ref cap) = self.wgc_capturer {
                        match cap.grab_fresh_frame_with_timeout(2_000) {
                            Ok((Some(fr), _)) => {
                                (before, width, height) = (fr.bgra, fr.width, fr.height);
                                host_frames = true;
                            }
                            Ok((None, _)) => {
                                return serde_json::json!({ "ok": false, "error": "no-fresh-before-frame" })
                                    .to_string()
                            }
                            Err(e) => {
                                return serde_json::json!({ "ok": false, "error": e }).to_string()
                            }
                        }
                    }
                }
                let evidence_dir = parsed
                    .get("evidence_dir")
                    .and_then(|v| v.as_str())
                    .map(std::path::PathBuf::from);
                let save_frame = |name: &str, bgra: &[u8], w: u32, h: u32| {
                    if let Some(dir) = evidence_dir.as_ref() {
                        let _ = std::fs::create_dir_all(dir);
                        let _ = std::fs::write(dir.join(format!("{name}_{w}x{h}.bgra")), bgra);
                    }
                };
                if host_frames {
                    save_frame("menu_hop_before", &before, width, height);
                }
                let resolved = if let Some(pair) = parsed
                    .get("resolved_center_px")
                    .and_then(|v| v.as_array())
                    .filter(|pair| dry_run && pair.len() == 2)
                {
                    let cx = pair.first().and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let cy = pair.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    Ok(([cx, cy], "dry-run-fixture"))
                } else {
                    crate::calibration_runner::resolve_menu_label_frame_center_with_stack(
                        &before, width, height, label, &stack,
                    )
                };
                let ([mut fx, mut fy], provenance) = match resolved {
                    Ok(r) => r,
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
                };
                if !dry_run {
                    if self.stopped || self.paused || self.lease.is_none() {
                        return serde_json::json!({
                            "ok": false,
                            "error": "host-not-leased-or-halted-for-live-menu-hop"
                        })
                        .to_string();
                    }
                    let hwnd = parsed
                        .get("hwnd")
                        .and_then(|v| v.as_u64())
                        .or(self.connected_hwnd)
                        .unwrap_or(0);
                    match self.guarded_resume(hwnd, &parsed) {
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                        // The screen may have changed while paused: find the button again on
                        // a fresh frame rather than click where it used to be.
                        #[cfg(windows)]
                        Ok(true) if host_frames => {
                            let Some(ref cap) = self.wgc_capturer else {
                                return serde_json::json!({ "ok": false, "error": "wgc-capturer-not-open" })
                                    .to_string();
                            };
                            let fresh = match cap.grab_fresh_frame_with_timeout(2_000) {
                                Ok((Some(fr), _)) => fr,
                                Ok((None, _)) => {
                                    return serde_json::json!({ "ok": false, "error": "no-fresh-before-frame" })
                                        .to_string()
                                }
                                Err(e) => {
                                    return serde_json::json!({ "ok": false, "error": e })
                                        .to_string()
                                }
                            };
                            match crate::calibration_runner::resolve_menu_label_frame_center_with_stack(
                                &fresh.bgra,
                                fresh.width,
                                fresh.height,
                                label,
                                &stack,
                            ) {
                                Ok(([x, y], _)) => (fx, fy) = (x, y),
                                Err(e) => {
                                    return serde_json::json!({ "ok": false, "error": format!("after resume: {e}") })
                                        .to_string()
                                }
                            }
                            save_frame(
                                "menu_hop_before_resumed",
                                &fresh.bgra,
                                fresh.width,
                                fresh.height,
                            );
                        }
                        Ok(_) => {}
                    }
                    let slug = parsed
                        .get("slug")
                        .and_then(|v| v.as_str())
                        .or(self.selected_workspace.as_deref())
                        .unwrap_or("");
                    let manifest = match self.mcp.read_workspace_manifest(slug) {
                        Ok(m) => m,
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    };
                    if let Some(err) = self.live_dispatch_refusal(hwnd, &manifest) {
                        return serde_json::json!({ "ok": false, "error": err }).to_string();
                    }
                    let lease_tok = maelstrom_core::capability_token::InputLeaseToken::acquire(
                        self.lease_generation.max(1),
                        "rust-job-deck-host-menu-hop",
                        now_ms,
                        5_000,
                    );
                    // `fx, fy` are capture-frame pixels (title bar included); the click needs
                    // client pixels. Refuse rather than click at an unconverted point.
                    #[cfg(windows)]
                    let Some((cx, cy)) =
                        crate::safe_input_actuator::SendInputScanCodeBackend::capture_frame_to_client(
                            hwnd, fx as i32, fy as i32,
                        )
                    else {
                        return serde_json::json!({
                            "ok": false,
                            "error": "could not map the frame point to client pixels; no click sent"
                        })
                        .to_string();
                    };
                    #[cfg(not(windows))]
                    let (cx, cy) = (fx as i32, fy as i32);
                    if let Err(err) = self.live_actuator.dispatch_long_hover_client_click(
                        hwnd,
                        cx,
                        cy,
                        &lease_tok,
                        now_ms,
                        || self.stopped || self.paused || self.ll_latched(),
                    ) {
                        return serde_json::json!({ "ok": false, "error": format!("{err:?}") })
                            .to_string();
                    }
                }
                // After a live click on host frames, the host judges the hop itself on a fresh
                // frame taken after a guarded settle (focus and takeover checked throughout).
                // Caller-reported labels are only for dry runs, where nothing was clicked.
                #[cfg(windows)]
                if !dry_run && host_frames {
                    let settle_ms = parsed
                        .get("settle_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1_500)
                        .min(5_000);
                    let hwnd = parsed
                        .get("hwnd")
                        .and_then(|v| v.as_u64())
                        .or(self.connected_hwnd)
                        .unwrap_or(0);
                    if let Some(ref clock) = self.host_clock_ms {
                        if let Err(err) = self.live_actuator.wait_for_foreground_and_countdown(
                            hwnd,
                            0,
                            settle_ms,
                            clock,
                            || self.stopped || self.paused || self.ll_latched(),
                        ) {
                            return serde_json::json!({ "ok": false, "clicked": true, "error": format!("{err:?}") })
                                .to_string();
                        }
                    }
                    let Some(ref cap) = self.wgc_capturer else {
                        return serde_json::json!({ "ok": false, "clicked": true, "error": "wgc-capturer-not-open" })
                            .to_string();
                    };
                    let after = match cap.grab_fresh_frame_with_timeout(2_000) {
                        Ok((Some(fr), _)) => fr,
                        Ok((None, _)) => {
                            return serde_json::json!({ "ok": false, "clicked": true, "error": "no-fresh-after-frame" })
                                .to_string()
                        }
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "clicked": true, "error": e })
                                .to_string()
                        }
                    };
                    save_frame("menu_hop_after", &after.bgra, after.width, after.height);
                    let (seen, missing, still) = crate::calibration_runner::judge_menu_hop_frame(
                        &after.bgra,
                        after.width,
                        after.height,
                        &expect_labels,
                        &gone_labels,
                    );
                    let hop_verified = (!expect_labels.is_empty() || !gone_labels.is_empty())
                        && missing.is_empty()
                        && still.is_empty();
                    return serde_json::json!({
                        "ok": true,
                        "dry_run": false,
                        "label": label,
                        "center_px": [fx, fy],
                        "target_provenance": provenance,
                        "hop_verified": hop_verified,
                        "verified_from": "host-fresh-after-frame",
                        "expected_seen": seen,
                        "expected_missing": missing,
                        "gone_still_visible": still,
                        "settle_ms": settle_ms,
                    })
                    .to_string();
                }
                let labels_after: Vec<String> = parsed
                    .get("labels_after")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                // Without host frames the click (if any) cannot be judged here; never report a
                // live hop verified from labels the caller supplied.
                let hop_verified = dry_run
                    && crate::calibration_runner::verify_menu_hop_labels(
                        &labels_after,
                        &expect_labels,
                        &gone_labels,
                    );
                serde_json::json!({
                    "ok": true,
                    "dry_run": dry_run,
                    "label": label,
                    "center_px": [fx, fy],
                    "target_provenance": provenance,
                    "hop_verified": hop_verified,
                    "verified_from": if dry_run { "caller-labels" } else { "unverified" },
                })
                .to_string()
            }
            "executive-frame" => {
                let ws = self
                    .selected_workspace
                    .clone()
                    .unwrap_or_else(|| String::from("unselected"));
                let tid = self
                    .connected_hwnd
                    .map_or_else(|| String::from("disconnected"), |h| format!("hwnd:{h}"));
                let clean = self.live_actuator.is_clean() && !self.recovery_notice_exists();
                let epoch = self.executive.sync_target_and_authority(
                    &ws,
                    &tid,
                    now_ms,
                    self.lease.is_some(),
                    self.preflight_owner.is_some(),
                    clean,
                    self.stopped || self.paused || self.ll_latched(),
                );
                let qos = if parsed
                    .get("apply_realtime_qos")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    Some(crate::win_edge_guards::configure_realtime_host_qos())
                } else {
                    None
                };

                let mut vibe_preview = None;
                if let Some(dir_val) = parsed.get("preview_vibe_directive") {
                    match serde_json::from_value::<maelstrom_core::executive_state::VibeDirective>(
                        dir_val.clone(),
                    ) {
                        Ok(directive) => {
                            let known_tags: Vec<String> = parsed
                                .get("known_tags")
                                .and_then(|v| serde_json::from_value(v.clone()).ok())
                                .unwrap_or_default();
                            let max_detent = parsed
                                .get("max_allowed_detent")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(2) as u8;
                            let req_detent = parsed
                                .get("requested_detent")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(u64::from(max_detent))
                                as u8;
                            let (spec, receipt, pins) =
                                maelstrom_core::executive_state::compile_vibe_directive(
                                    &directive,
                                    &known_tags,
                                    max_detent,
                                    req_detent,
                                    &[],
                                );
                            let tag_refs: Vec<&str> =
                                known_tags.iter().map(String::as_str).collect();
                            let gbnf = crate::steward_provider::build_job_card_gbnf_grammar(
                                &tag_refs, max_detent,
                            );
                            vibe_preview = Some(serde_json::json!({
                                "job_card": spec,
                                "gambit_receipt": receipt,
                                "ambiguity_pins": pins,
                                "gbnf_grammar": gbnf,
                            }));
                        }
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid preview_vibe_directive: {e}")
                            })
                            .to_string()
                        }
                    }
                }

                let mut reverse_receipt = None;
                if let Some(card_val) = parsed.get("reverse_describe_job_card") {
                    match serde_json::from_value::<maelstrom_core::executive_state::JobCardSpec>(
                        card_val.clone(),
                    ) {
                        Ok(spec) => {
                            reverse_receipt = Some(
                                maelstrom_core::executive_state::describe_job_card_in_plain_english(
                                    &spec,
                                    0,
                                    0,
                                    None,
                                    Vec::new(),
                                ),
                            );
                        }
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid reverse_describe_job_card: {e}")
                            })
                            .to_string()
                        }
                    }
                }

                let mut umwelt_projection = None;
                if let Some(umwelt_path) = parsed.get("umwelt_read").and_then(|v| v.as_str()) {
                    match self.executive.read_umwelt_projection(umwelt_path) {
                        Ok(proj) => umwelt_projection = Some(proj),
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": e,
                            })
                            .to_string()
                        }
                    }
                }

                serde_json::json!({
                    "ok": true,
                    "epoch": epoch,
                    "frame": self.executive.frame,
                    "autonomy_tier": self.executive.autonomy_tier,
                    "homeostasis": self.executive.homeostasis,
                    "active_job_card": self.executive.active_job_card,
                    "latest_gambit_receipt": self.executive.latest_gambit_receipt,
                    "pending_ambiguity_pins": self.executive.pending_ambiguity_pins,
                    "fourth_wall_inbox": self.executive.fourth_wall_inbox,
                    "active_side_quest": self.executive.active_side_quest,
                    "pitched_side_quests": self.executive.pitched_side_quests,
                    "monologue_stream": self.executive.monologue_stream,
                    "umwelt_projection": umwelt_projection,
                    "vibe_preview": vibe_preview,
                    "reverse_receipt": reverse_receipt,
                    "realtime_qos": qos,
                })
                .to_string()
            }
            "executive-step" => {
                use maelstrom_core::executive_state::{
                    ExecutionRequest, PreservationPolicy, TargetScopedFact, TrainingCorpusManifest,
                };

                let ws = parsed
                    .get("workspace_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| self.selected_workspace.clone())
                    .unwrap_or_else(|| String::from("unselected"));
                let tid = self
                    .connected_hwnd
                    .map_or_else(|| String::from("disconnected"), |h| format!("hwnd:{h}"));
                let pin_ok = self.preflight_owner.is_some()
                    || parsed
                        .get("dry_run_pin_verified")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                let clean = self.live_actuator.is_clean() && !self.recovery_notice_exists();
                let _ = self.executive.sync_target_and_authority(
                    &ws,
                    &tid,
                    now_ms,
                    self.lease.is_some(),
                    pin_ok,
                    clean,
                    self.stopped || self.paused || self.ll_latched(),
                );

                if let Some(pol_val) = parsed.get("preservation_policy") {
                    match serde_json::from_value::<PreservationPolicy>(pol_val.clone()) {
                        Ok(pol) => self.executive.frame.preservation = pol,
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "error": format!("invalid preservation_policy: {e}")
                            })
                            .to_string()
                        }
                    }
                }

                if let Some(facts_arr) = parsed.get("ingest_facts").and_then(|v| v.as_array()) {
                    for f_val in facts_arr {
                        match serde_json::from_value::<TargetScopedFact>(f_val.clone()) {
                            Ok(fact) => {
                                if let Err(err) = self.executive.context_fence.ingest_fact(fact) {
                                    return serde_json::json!({
                                        "ok": false,
                                        "error": err,
                                    })
                                    .to_string();
                                }
                            }
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid TargetScopedFact: {e}")
                                })
                                .to_string()
                            }
                        }
                    }
                }

                if let Some(corpus_val) = parsed.get("authorize_corpus_promotion") {
                    let corpus: TrainingCorpusManifest =
                        match serde_json::from_value(corpus_val.clone()) {
                            Ok(c) => c,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid TrainingCorpusManifest: {e}")
                                })
                                .to_string()
                            }
                        };
                    let cap_id = parsed
                        .get("capability_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("promoted.capability");
                    match corpus.authorize_downward_promotion(
                        cap_id,
                        maelstrom_core::intelligence_ladder::IntelligenceTier::Tier2Statistical,
                        maelstrom_core::intelligence_ladder::IntelligenceTier::Tier0Deterministic,
                    ) {
                        Ok(promo) => {
                            return serde_json::json!({
                                "ok": true,
                                "promotion": promo,
                            })
                            .to_string()
                        }
                        Err(e) => {
                            return serde_json::json!({ "ok": false, "error": e }).to_string()
                        }
                    }
                }

                if let Some(dir_val) = parsed.get("load_vibe_directive") {
                    let directive: maelstrom_core::executive_state::VibeDirective =
                        match serde_json::from_value(dir_val.clone()) {
                            Ok(d) => d,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid load_vibe_directive: {e}")
                                })
                                .to_string()
                            }
                        };
                    let known_tags: Vec<String> = parsed
                        .get("known_tags")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    let max_detent = parsed
                        .get("max_allowed_detent")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(2) as u8;
                    let req_detent = parsed
                        .get("requested_detent")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(u64::from(max_detent))
                        as u8;
                    let (receipt, pins) = self.executive.load_vibe_directive(
                        &directive,
                        &known_tags,
                        max_detent,
                        req_detent,
                        &[],
                    );
                    if let Some(spec) = self.executive.active_job_card.clone() {
                        if let Ok((clamped, extra_pins)) =
                            crate::steward_provider::validate_and_clamp_steward_job_card(
                                spec,
                                &known_tags,
                                max_detent,
                            )
                        {
                            self.executive.active_job_card = Some(clamped);
                            for ep in extra_pins {
                                if !self
                                    .executive
                                    .pending_ambiguity_pins
                                    .iter()
                                    .any(|p| p.unresolved_symbol == ep.unresolved_symbol)
                                {
                                    self.executive.pending_ambiguity_pins.push(ep);
                                }
                            }
                        }
                    }
                    return serde_json::json!({
                        "ok": true,
                        "job_card": self.executive.active_job_card,
                        "gambit_receipt": receipt,
                        "ambiguity_pins": pins,
                        "fourth_wall_inbox": self.executive.fourth_wall_inbox,
                    })
                    .to_string();
                }

                if let Some(pin_obj) = parsed.get("resolve_ambiguity_pin") {
                    let pin_id = pin_obj.get("pin_id").and_then(|v| v.as_u64()).unwrap_or(0);
                    let bound_tag = pin_obj
                        .get("bound_tag")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let Some(mut job) = self.executive.active_job_card.take() else {
                        return serde_json::json!({
                            "ok": false,
                            "error": "no active_job_card loaded on HostExecutive"
                        })
                        .to_string();
                    };
                    let res = maelstrom_core::executive_state::resolve_ambiguity_pin_on_job_card(
                        &mut job,
                        &mut self.executive.pending_ambiguity_pins,
                        pin_id,
                        bound_tag,
                    );
                    self.executive.active_job_card = Some(job);
                    return match res {
                        Ok(receipt) => {
                            self.executive.latest_gambit_receipt = Some(receipt.clone());
                            serde_json::json!({
                                "ok": true,
                                "gambit_receipt": receipt,
                                "pending_ambiguity_pins": self.executive.pending_ambiguity_pins,
                            })
                            .to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    };
                }

                if let Some(refine_txt) =
                    parsed.get("refine_vibe_directive").and_then(|v| v.as_str())
                {
                    let known_tags: Vec<String> = parsed
                        .get("known_tags")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    let Some(mut job) = self.executive.active_job_card.take() else {
                        return serde_json::json!({
                            "ok": false,
                            "error": "no active_job_card loaded to refine"
                        })
                        .to_string();
                    };
                    let res = maelstrom_core::executive_state::apply_vibe_refinement_delta(
                        &mut job,
                        refine_txt,
                        &known_tags,
                    );
                    self.executive.active_job_card = Some(job);
                    return match res {
                        Ok((receipt, new_pins)) => {
                            self.executive.pending_ambiguity_pins.extend(new_pins);
                            self.executive.latest_gambit_receipt = Some(receipt.clone());
                            serde_json::json!({
                                "ok": true,
                                "gambit_receipt": receipt,
                                "job_card": self.executive.active_job_card,
                            })
                            .to_string()
                        }
                        Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                    };
                }

                if let Some(npc_val) = parsed.get("evaluate_npc_dialogue") {
                    let obs: maelstrom_core::executive_state::NpcDialogueObservation =
                        match serde_json::from_value(npc_val.clone()) {
                            Ok(o) => o,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid NpcDialogueObservation: {e}")
                                })
                                .to_string()
                            }
                        };
                    let decision = self.executive.evaluate_npc_dialogue_turn(&obs);
                    return serde_json::json!({
                        "ok": true,
                        "decision": decision,
                        "fourth_wall_inbox": self.executive.fourth_wall_inbox,
                    })
                    .to_string();
                }

                if let Some(soc_val) = parsed.get("evaluate_peer_social") {
                    let obs: maelstrom_core::executive_state::SocialObservation =
                        match serde_json::from_value(soc_val.clone()) {
                            Ok(o) => o,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid SocialObservation: {e}")
                                })
                                .to_string()
                            }
                        };
                    let decision = self.executive.evaluate_peer_social_turn(&obs);
                    if matches!(
                        decision,
                        maelstrom_core::executive_state::SocialTurnDecision::HardPauseForHumanVerification(_)
                            | maelstrom_core::executive_state::SocialTurnDecision::ImmediatePauseAndNotify(_)
                    ) {
                        self.paused = true;
                        self.emergency_release_live_inputs();
                        self.dispatch_supervisor.explicit_pause(now_ms as f64);
                    }
                    return serde_json::json!({
                        "ok": true,
                        "decision": decision,
                        "host_paused": self.paused,
                        "fourth_wall_inbox": self.executive.fourth_wall_inbox,
                    })
                    .to_string();
                }

                if let Some(cue_val) = parsed.get("director_cue") {
                    let cue: maelstrom_core::gamer_cognition::DirectorCue =
                        match serde_json::from_value(cue_val.clone()) {
                            Ok(c) => c,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid DirectorCue: {e}")
                                })
                                .to_string()
                            }
                        };
                    let note = self.executive.apply_director_cue(cue);
                    return serde_json::json!({
                        "ok": true,
                        "note": note,
                        "autonomy_tier": self.executive.autonomy_tier,
                        "latest_gambit_receipt": self.executive.latest_gambit_receipt,
                    })
                    .to_string();
                }

                if let Some(sq_val) = parsed.get("propose_side_quest") {
                    let quest: maelstrom_core::executive_state::EpistemicSideQuest =
                        match serde_json::from_value(sq_val.clone()) {
                            Ok(q) => q,
                            Err(e) => {
                                return serde_json::json!({
                                    "ok": false,
                                    "error": format!("invalid EpistemicSideQuest: {e}")
                                })
                                .to_string()
                            }
                        };
                    let vitals_q16 = parsed
                        .get("current_vitals_q16")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(55_000) as u16;
                    let disposition = self
                        .executive
                        .evaluate_epistemic_side_quest(quest, vitals_q16);
                    return serde_json::json!({
                        "ok": true,
                        "disposition": disposition,
                        "active_side_quest": self.executive.active_side_quest,
                        "pitched_side_quests": self.executive.pitched_side_quests,
                    })
                    .to_string();
                }

                if let Some(teth_obj) = parsed.get("step_detour_tether") {
                    let dt_ticks = teth_obj
                        .get("elapsed_ticks_delta")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(60) as u16;
                    let haz = teth_obj
                        .get("observed_hazard_q16")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u16;
                    let dist = teth_obj
                        .get("observed_dist_norm_q16")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u16;
                    let done = teth_obj
                        .get("sample_completed")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let disposition = self
                        .executive
                        .step_active_detour_tether(dt_ticks, haz, dist, done);
                    return serde_json::json!({
                        "ok": true,
                        "disposition": disposition,
                        "active_side_quest": self.executive.active_side_quest,
                        "monologue_stream": self.executive.monologue_stream,
                    })
                    .to_string();
                }

                let Some(req_val) = parsed.get("request") else {
                    return serde_json::json!({
                        "ok": false,
                        "error": "executive-step requires 'request' (ExecutionRequest)"
                    })
                    .to_string();
                };
                let req: ExecutionRequest = match serde_json::from_value(req_val.clone()) {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({
                            "ok": false,
                            "error": format!("invalid ExecutionRequest: {e}")
                        })
                        .to_string()
                    }
                };
                let modal_flags = parsed
                    .get("modal_flags")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32;
                let result = self.executive.step(&req, modal_flags, None);
                serde_json::json!({
                    "ok": result.admitted,
                    "result": result,
                    "frame": self.executive.frame,
                })
                .to_string()
            }
            _ => route_deck_command(request_json),
        }
    }

    #[inline(never)]
    fn handle_mpck_command(&self, cmd: &str, parsed: &serde_json::Value) -> String {
        let default_caps = vec![
            String::from("skeleton_read"),
            String::from("fact_publish"),
            String::from("propose_only"),
        ];
        match cmd {
            "mpck-inspect" => {
                let p = parsed.get("path").and_then(|v| v.as_str()).unwrap_or("");
                match crate::mpck_tools::mpck_inspect_file(Path::new(p)) {
                    Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "mpck-verify" => {
                let p = parsed.get("path").and_then(|v| v.as_str()).unwrap_or("");
                match crate::mpck_tools::mpck_verify_file(Path::new(p), &default_caps) {
                    Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "mpck-verify-sidecars" => {
                let p = parsed.get("path").and_then(|v| v.as_str()).unwrap_or("");
                let root = parsed
                    .get("sidecar_root")
                    .and_then(|v| v.as_str())
                    .unwrap_or(".");
                let fuel = parsed
                    .get("fuel_budget")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10_000);
                match crate::mpck_tools::mpck_preflight_external_sidecars(
                    Path::new(p),
                    Path::new(root),
                    fuel,
                ) {
                    Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "mpck-diff" => {
                let a = parsed
                    .get("left_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let b = parsed
                    .get("right_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match crate::mpck_tools::mpck_diff_files(Path::new(a), Path::new(b)) {
                    Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "mpck-pack-workspace" => {
                let slug = parsed
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .or(self.selected_workspace.as_deref())
                    .unwrap_or("minecraft");
                let out_path = parsed
                    .get("output_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let Some(games_dir) = self.mcp.games_dir() else {
                    return serde_json::json!({ "ok": false, "error": "games_dir not bound" })
                        .to_string();
                };
                let ws_path = games_dir.join(slug);
                let spec = crate::mpck_tools::WorkspaceMpckCompileSpec {
                    pack_id: format!("{slug}-cartridge"),
                    external_sidecars: Self::discover_workspace_sidecars(&ws_path),
                    ..Default::default()
                };
                match crate::mpck_tools::compile_workspace_to_mpck_file(
                    games_dir,
                    slug,
                    &spec,
                    Path::new(out_path),
                ) {
                    Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            "mpck-convert-si" => {
                let si_path = parsed.get("si_path").and_then(|v| v.as_str()).unwrap_or("");
                let out_path = parsed
                    .get("output_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let game_id = parsed
                    .get("game_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("dodge");
                let pol = maelstrom_core::mpck_si_bridge::SiConversionPolicy {
                    pack_id: format!("{game_id}-si-v3"),
                    game_id: game_id.to_string(),
                    pack_revision: String::from("0.1.0-si-conv"),
                    archetype: String::from("3d-action"),
                    external_weights_rel_path: format!("sidecars/{game_id}.si_b1"),
                    weights_license_spdx: String::from("Apache-2.0"),
                    requested_capabilities: vec![String::from("skeleton_read")],
                    host_granted_capabilities: default_caps,
                    keep_out_semantics: vec![String::from("volume_change")],
                    created_at_utc: String::from("2026-12-01T00:00:00Z"),
                };
                match crate::mpck_tools::mpck_convert_si_file(
                    Path::new(si_path),
                    Path::new(out_path),
                    &pol,
                ) {
                    Ok(rep) => serde_json::json!({ "ok": true, "report": rep }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                }
            }
            _ => serde_json::json!({ "ok": false, "error": "unknown-mpck-cmd" }).to_string(),
        }
    }

    #[inline(never)]
    fn handle_card_stack_step(&mut self, parsed: &serde_json::Value) -> String {
        use maelstrom_core::card_stack::{ActionCardSpec, GoalIntent, StackObservation};
        let human_confirmed = parsed
            .get("human_confirmed")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if parsed
            .get("refill_budget")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            self.card_stack.refill_pip_budget();
        }
        if let Some(goal_val) = parsed.get("set_goal") {
            if let Ok(goal) = serde_json::from_value::<GoalIntent>(goal_val.clone()) {
                self.card_stack.set_goal(goal);
            }
        }
        if let Some(push_val) = parsed.get("push_card") {
            let card: ActionCardSpec = match serde_json::from_value(push_val.clone()) {
                Ok(c) => c,
                Err(e) => {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("invalid ActionCardSpec: {e}")
                    })
                    .to_string()
                }
            };
            if let Err(err) = self.card_stack.push_card(card, human_confirmed) {
                return serde_json::json!({ "ok": false, "push_error": err }).to_string();
            }
        }
        let obs = StackObservation {
            ro_truth_bits: parsed
                .get("ro_truth_bits")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            observed_anchor_hash: parsed
                .get("observed_anchor_hash")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            postcondition_delta_mask: parsed
                .get("postcondition_delta_mask")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            delta_proper_ms: parsed
                .get("delta_proper_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(16) as u32,
            human_confirmed,
        };
        let outcome = self.card_stack.step_top(obs);
        serde_json::json!({
            "ok": true,
            "depth": self.card_stack.depth(),
            "remaining_pip_budget_ms": self.card_stack.remaining_pip_budget_ms(),
            "goal": self.card_stack.goal(),
            "outcome": outcome,
        })
        .to_string()
    }

    #[inline(never)]
    fn handle_hdc_som_classify(&mut self, parsed: &serde_json::Value) -> String {
        use maelstrom_core::multi_radix_frame::{
            compute_jump_flood_sdf_64x64, sdf_escape_vector, SdfCell, TernaryBitPlane64x64, Trit,
            GRID_CELLS,
        };
        use maelstrom_core::ternary_hdc::encode_multimodal_frame;
        let win_sig = parsed
            .get("window_signature")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let audio_sig = parsed
            .get("audio_cue_hash")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let act_sig = parsed
            .get("last_action_hash")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let mut base_plane = Box::new(TernaryBitPlane64x64::new());
        if let Some(hazards) = parsed.get("hazard_cells").and_then(|v| v.as_array()) {
            for h in hazards {
                let gx = h.get("gx").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let gy = h.get("gy").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                base_plane.set(gx, gy, Trit::Neg);
            }
        }
        if let Some(targets) = parsed.get("target_cells").and_then(|v| v.as_array()) {
            for t in targets {
                let gx = t.get("gx").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let gy = t.get("gy").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                base_plane.set(gx, gy, Trit::Pos);
            }
        }
        if let Some(click) = parsed.get("stamp_click") {
            let gx = click.get("gx").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let gy = click.get("gy").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let ticks = click.get("ticks").and_then(|v| v.as_u64()).unwrap_or(3) as u8;
            self.ca_grid.stamp_click_refractory(gx, gy, ticks);
        }
        self.ca_grid.step_3x3_ca(&base_plane);
        let mut sdf: Box<[SdfCell; GRID_CELLS]> = vec![SdfCell::unseeded(); GRID_CELLS]
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| Box::new([SdfCell::unseeded(); GRID_CELLS]));
        let hazard_seeds = compute_jump_flood_sdf_64x64(&self.ca_grid.affordance_plane, &mut sdf);
        let qx = parsed
            .get("query_gx")
            .and_then(|v| v.as_u64())
            .unwrap_or(32) as usize;
        let qy = parsed
            .get("query_gy")
            .and_then(|v| v.as_u64())
            .unwrap_or(32) as usize;
        let (dist_sq, esc_dx, esc_dy) = sdf_escape_vector(&sdf, qx, qy);

        let hv = Box::new(encode_multimodal_frame(
            win_sig,
            &self.ca_grid.affordance_plane,
            audio_sig,
            act_sig,
        ));
        if let (Some(node), Some(deck_id)) = (
            parsed.get("pin_node").and_then(|v| v.as_u64()),
            parsed.get("pin_deck_id").and_then(|v| v.as_str()),
        ) {
            let _ = self
                .ternary_som
                .pin_one_shot_prototype(node as usize, *hv, deck_id);
        }
        let min_cos = parsed
            .get("min_cosine_permille")
            .and_then(|v| v.as_i64())
            .unwrap_or(600) as i32;
        let verdict = self.ternary_som.classify_screen(&hv, min_cos);
        let freq = self.cms_sketch.observe(win_sig ^ act_sig);
        serde_json::json!({
            "ok": true,
            "verdict": verdict,
            "cms_frequency_upper_bound": freq,
            "hazard_seeds": hazard_seeds,
            "sdf_escape": { "dist_sq": dist_sq, "dx": esc_dx, "dy": esc_dy },
        })
        .to_string()
    }

    #[inline(never)]
    fn handle_differential_lineage_eval(
        &mut self,
        parsed: &serde_json::Value,
        now_ms: u64,
    ) -> String {
        use maelstrom_core::differential_lineage::{FactPredicateRule, HypotheticalFactDelta};
        if let Some(rules) = parsed.get("register_rules").and_then(|v| v.as_array()) {
            for r in rules {
                if let Ok(rule) = serde_json::from_value::<FactPredicateRule>(r.clone()) {
                    self.diff_lineage.register_rule(rule);
                }
            }
        }
        let mut flipped = Vec::new();
        if let Some(facts) = parsed.get("upsert_facts").and_then(|v| v.as_array()) {
            for f in facts {
                let ts = f
                    .get("revision_ts_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(now_ms);
                let obs_id = f
                    .get("observation_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("obs");
                let key = f.get("fact_key").and_then(|v| v.as_str()).unwrap_or("");
                let val = f.get("value_q16").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                if !key.is_empty() {
                    flipped.extend(self.diff_lineage.upsert_fact(ts, obs_id, key, val));
                }
            }
        }
        let counterfactual = parsed
            .get("counterfactual_deltas")
            .and_then(|v| serde_json::from_value::<Vec<HypotheticalFactDelta>>(v.clone()).ok())
            .map(|deltas| self.diff_lineage.evaluate_counterfactual(&deltas));
        let attribution = parsed
            .get("trace_rule_id")
            .and_then(|v| v.as_str())
            .and_then(|rid| {
                let before = parsed
                    .get("at_or_before_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(now_ms);
                self.diff_lineage
                    .trace_rule_flip_at_or_before(rid, before)
                    .cloned()
            });
        serde_json::json!({
            "ok": true,
            "flipped_rules": flipped,
            "counterfactual": counterfactual,
            "attribution": attribution,
            "delta_log_len": self.diff_lineage.delta_log_len(),
        })
        .to_string()
    }

    #[inline(never)]
    fn handle_target_track_step(&mut self, parsed: &serde_json::Value) -> String {
        use maelstrom_reflex::onnx_detector::UiDetectionBox;
        use maelstrom_reflex::{evaluate_tracking_replay, ByteTrackConfig, TrackingReplaySample};

        if parsed
            .get("clear")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            self.target_tracker.clear();
        }

        // Offline occlusion & latency-jitter replay benchmark mode (`PROP-TRACK-01` evidence gate).
        if let Some(samples_arr) = parsed.get("replay_samples").and_then(|v| v.as_array()) {
            let target_class = parsed
                .get("target_class_id")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let mut samples = Vec::with_capacity(samples_arr.len());
            for item in samples_arr {
                let dt_s = item
                    .get("dt_s")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0 / 60.0);
                let latency_s = item
                    .get("capture_to_input_latency_s")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.0 / 60.0);
                let tx = item.get("truth_x").and_then(|v| v.as_f64()).unwrap_or(0.5);
                let ty = item.get("truth_y").and_then(|v| v.as_f64()).unwrap_or(0.5);
                let dets = parse_ui_detection_boxes(item.get("detections"));
                samples.push(TrackingReplaySample {
                    dt_s,
                    capture_to_input_latency_s: latency_s,
                    truth_at_actuation: (tx, ty),
                    detections: dets,
                });
            }
            let report =
                evaluate_tracking_replay(&samples, target_class, ByteTrackConfig::default());
            return serde_json::json!({
                "ok": true,
                "mode": "replay_benchmark",
                "total_frames": report.total_frames,
                "raw_drop_frames": report.raw_drop_frames,
                "kalman_drop_frames": report.kalman_drop_frames,
                "raw_rmse": report.raw_rmse,
                "kalman_rmse": report.kalman_rmse,
            })
            .to_string();
        }

        let dt_s = parsed
            .get("dt_s")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0 / 60.0);
        let lead_s = parsed
            .get("lead_s")
            .and_then(|v| v.as_f64())
            .unwrap_or(2.0 / 60.0);
        let class_filter = parsed
            .get("class_filter")
            .and_then(|v| v.as_u64())
            .map(|c| c as usize);
        let dets: Vec<UiDetectionBox> = parse_ui_detection_boxes(parsed.get("detections"));
        let all_tracks = self.target_tracker.update(&dets, dt_s);
        let primary = self.target_tracker.primary_target(class_filter).map(|t| {
            let (lx, ly) = t.lead_position(lead_s);
            serde_json::json!({
                "track_id": t.track_id,
                "class_id": t.class_id,
                "lifecycle": format!("{:?}", t.lifecycle),
                "x": t.x,
                "y": t.y,
                "vx": t.vx,
                "vy": t.vy,
                "lead_x": lx,
                "lead_y": ly,
                "confidence": t.confidence,
                "hits": t.hits,
                "coast_frames": t.coast_frames,
            })
        });
        serde_json::json!({
            "ok": true,
            "active_track_count": all_tracks.len(),
            "confirmed_or_coasting_count": self.target_tracker.confirmed_or_coasting_targets().len(),
            "primary_target": primary,
        })
        .to_string()
    }

    /// Fills the selected pack's skeleton world from this tick's sensor readings and projects
    /// it into `skeleton_tags` (the pack's lexicon decides which node each reading lands on;
    /// nothing here names a game). A reading older than [`SKELETON_READING_MAX_AGE_MS`] drops
    /// out of the tags, and with no pack selected every skeleton tag is cleared, so rungs see
    /// absent data rather than a previous pack's or a frozen value.
    fn step_skeleton(
        &mut self,
        readings: Option<
            &std::collections::BTreeMap<String, crate::adapter_sensors::SensorFactValue>,
        >,
        now_ms: u64,
    ) -> Option<serde_json::Value> {
        use crate::adapter_sensors::SensorFactValue;
        use maelstrom_core::logical_contract::{
            AttachmentPlane, LogicalKey, LogicalValue, Observation,
        };
        use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};

        let Some(slug) = self.selected_workspace.clone() else {
            self.skeleton_world = None;
            self.skeleton_tags.sync_skeleton_tags(Vec::new());
            return None;
        };
        if self.skeleton_world.as_ref().map(|(s, _)| s) != Some(&slug) {
            let world = self
                .mcp
                .games_dir()
                .and_then(|dir| std::fs::read_to_string(dir.join(&slug).join("lexicon.json")).ok())
                .and_then(|raw| GameLexiconPack::from_json(&raw).ok())
                .and_then(|pack| ShadowEcsWorld::from_pack(&pack).ok());
            self.skeleton_world = Some((slug.clone(), world));
        }
        let Some((_, Some(world))) = self.skeleton_world.as_mut() else {
            self.skeleton_tags.sync_skeleton_tags(Vec::new());
            return Some(serde_json::json!({ "workspace": slug, "error": "lexicon-unavailable" }));
        };
        let now_ns = now_ms.saturating_mul(1_000_000);
        let mut mounted = 0usize;
        for (sensor, fact) in readings.into_iter().flatten() {
            let value = match fact {
                SensorFactValue::Ratio(r) => LogicalValue::Float(*r),
                SensorFactValue::Text(t) => LogicalValue::Text(t.clone()),
                SensorFactValue::Matched { matched, .. } => LogicalValue::Bool(*matched),
                SensorFactValue::Unknown(_) => continue,
            };
            let Ok(key) = LogicalKey::new(sensor) else {
                continue;
            };
            let obs = Observation {
                key,
                value,
                timestamp_ns: now_ns,
                plane: AttachmentPlane::Surface,
                source: "maelstrom.sensors".into(),
                epoch_generation: 1,
            };
            // A reading the world refuses (invalid value, clock went backwards) is skipped; the
            // node keeps its previous reading, which then ages out of the tags.
            mounted += world.ingest_observation(&obs).unwrap_or(0);
        }
        let tags = world.project_path_tags(now_ns, SKELETON_READING_MAX_AGE_MS * 1_000_000);
        self.skeleton_tags.sync_skeleton_tags(tags);
        let projected: std::collections::BTreeMap<&String, &f64> = self
            .skeleton_tags
            .raw_tags()
            .iter()
            .filter(|(n, _)| maelstrom_core::native_lexicon::is_skeleton_tag_name(n))
            .collect();
        Some(serde_json::json!({ "workspace": slug, "mounted": mounted, "tags": projected }))
    }

    /// The host's tag table: skeleton tags from the selected pack plus the `sys.*` / `nav.*` /
    /// `cmd.*` tags. Rungs scanned by the host read this.
    pub fn skeleton_tags(&self) -> &maelstrom_core::tag_db::TagDatabase {
        &self.skeleton_tags
    }

    #[inline(never)]
    /// Creature detections for the loop's target tracker, from the perception source the
    /// selected pack declares in `provides_data` (an `adapter_hook` whose `provider_id` is
    /// [`CREATURE_SIGHT_PROVIDER`]). A pack that declares none feeds nothing: the superflat
    /// background model would read W101 or real terrain as noise. Coordinates are fractions
    /// of the frame, the tracker's units (its centroid gate is 0.18 of the frame).
    fn creature_detections(
        &mut self,
        frame: Option<(&[u8], u32, u32)>,
    ) -> Vec<maelstrom_reflex::onnx_detector::UiDetectionBox> {
        let Some((bgra, w, h)) = frame else {
            return Vec::new();
        };
        let slug = self.selected_workspace.clone().unwrap_or_default();
        let declared = match &self.creature_sight_pack {
            Some((s, on)) if *s == slug => *on,
            _ => {
                let on = self.mcp.read_workspace_manifest(&slug).is_ok_and(|m| {
                    m.provides_data.values().any(|b| {
                        matches!(b, maelstrom_core::adapter_manifest::SensorBinding::AdapterHook {
                            provider_id, ..
                        } if provider_id == CREATURE_SIGHT_PROVIDER)
                    })
                });
                self.creature_sight_pack = Some((slug, on));
                on
            }
        };
        if !declared || w == 0 || h == 0 {
            return Vec::new();
        }
        crate::entity_sight::entity_blobs_bgra(
            bgra,
            w,
            h,
            crate::entity_sight::BackgroundModel::Superflat,
        )
        .into_iter()
        .map(|b| maelstrom_reflex::onnx_detector::UiDetectionBox {
            class_id: 0,
            cx: (b.cx / f64::from(w)) as f32,
            cy: (b.cy / f64::from(h)) as f32,
            width: b.w as f32 / w as f32,
            height: b.h as f32 / h as f32,
            // More samples, steadier blob: 12+ samples clears the tracker's 0.60 high gate.
            confidence: (b.samples as f32 / 20.0).clamp(0.15, 0.95),
        })
        .collect()
    }

    fn step_closed_loop_organs(
        &mut self,
        frame: Option<(&[u8], u32, u32)>,
        audio_ring_len: usize,
        now_ms: u64,
    ) -> serde_json::Value {
        use maelstrom_core::card_stack::StackObservation;
        use maelstrom_core::multi_radix_frame::{
            compute_jump_flood_sdf_64x64, SdfCell, TernaryBitPlane64x64, GRID_CELLS,
        };
        use maelstrom_core::ternary_hdc::encode_multimodal_frame;

        let mut aer_plane = Box::new(TernaryBitPlane64x64::new());
        let aer_stats = frame.map(|(bgra, w, h)| {
            self.aer_tracker
                .process_bgra_aer(bgra, w as usize, h as usize, &mut aer_plane)
        });

        self.ca_grid.step_3x3_ca(&aer_plane);
        let mut sdf: Box<[SdfCell; GRID_CELLS]> = vec![SdfCell::unseeded(); GRID_CELLS]
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| Box::new([SdfCell::unseeded(); GRID_CELLS]));
        let hazard_seeds = compute_jump_flood_sdf_64x64(&self.ca_grid.affordance_plane, &mut sdf);

        let win_sig = self.connected_hwnd.unwrap_or(0);
        let aer_events = aer_stats
            .map(|s| s.pos_events.saturating_add(s.neg_events))
            .unwrap_or(0);
        let hv = Box::new(encode_multimodal_frame(
            win_sig,
            &self.ca_grid.affordance_plane,
            audio_ring_len as u64,
            self.last_action_hash,
        ));
        let som_verdict = self.ternary_som.classify_screen(&hv, 600);
        let scene_sig = win_sig
            ^ self.last_action_hash
            ^ (u64::from(aer_events > 0) << 63)
            ^ u64::from(hazard_seeds);
        let cms_freq = self.cms_sketch.observe(scene_sig);

        // Creatures the selected pack's declared perception sees (none for packs that declare
        // no creature source), so the tracker's primary target is a real thing on screen.
        let creatures = self.creature_detections(frame);
        let _ = self.target_tracker.update(&creatures, 1.0 / 60.0);
        let primary_target = self.target_tracker.primary_target(None);
        {
            let mut truth = self.multi_radix_frame.truth_writer();
            truth.begin_tick(self.step_counter);
            truth.write_ro_cell(0, 0, u16::from(self.lease.is_some()));
            truth.write_ro_cell(1, 0, u16::from(self.paused));
            truth.write_ro_cell(2, 0, u16::from(self.stopped));
            truth.write_ro_cell(3, 0, aer_events);
            truth.write_ro_cell(4, 0, u16::from(primary_target.is_some()));
        }
        let dirty_ro_cells = self.multi_radix_frame.popcnt_dirty_ro_cells();

        let ro_bits = u64::from(self.lease.is_some())
            | (u64::from(!self.paused) << 1)
            | (u64::from(aer_events > 0) << 2)
            | (u64::from(primary_target.is_some()) << 3);
        let stack_outcome = if self.card_stack.depth() > 0 {
            Some(self.card_stack.step_top(StackObservation {
                ro_truth_bits: ro_bits,
                observed_anchor_hash: win_sig,
                postcondition_delta_mask: u64::from(aer_events > 0),
                delta_proper_ms: 16,
                human_confirmed: false,
            }))
        } else {
            None
        };

        let obs_tag = format!("tick-{}", self.step_counter);
        let mut flipped_rules = Vec::new();
        flipped_rules.extend(self.diff_lineage.upsert_fact(
            now_ms,
            &obs_tag,
            "tick.aer_events",
            i32::from(aer_events),
        ));
        flipped_rules.extend(self.diff_lineage.upsert_fact(
            now_ms,
            &obs_tag,
            "tick.hazard_seeds",
            hazard_seeds as i32,
        ));
        flipped_rules.extend(self.diff_lineage.upsert_fact(
            now_ms,
            &obs_tag,
            "tick.tracker_active",
            i32::from(primary_target.is_some()),
        ));

        serde_json::json!({
            "aer": aer_stats,
            "hazard_seeds": hazard_seeds,
            "som_verdict": som_verdict,
            "cms_frequency_upper_bound": cms_freq,
            "dirty_ro_cells": dirty_ro_cells,
            "primary_target": primary_target.map(|t| {
                let (lx, ly) = t.lead_position(2.0 / 60.0);
                serde_json::json!({
                    "track_id": t.track_id,
                    "class_id": t.class_id,
                    "lifecycle": format!("{:?}", t.lifecycle),
                    "x": t.x,
                    "y": t.y,
                    "lead_x": lx,
                    "lead_y": ly,
                    "coast_frames": t.coast_frames,
                })
            }),
            "stack_depth": self.card_stack.depth(),
            "stack_outcome": stack_outcome,
            "flipped_rules": flipped_rules,
        })
    }

    /// Executes one bounded host tick:
    /// 1. Enforces pause/stop/LL-hook takeover; if triggered, releases any held OS lease immediately.
    /// 2. Evaluates selected workspace manifest sensors from `frame_override` or live WGC capture.
    /// 3. Steps the unified closed-loop perception/HDC/tracker/card-stack/lineage organs.
    /// 4. Journals the tick in `DurableOperationScheduler`.
    pub fn run_bounded_tick(
        &mut self,
        rois: &std::collections::BTreeMap<String, crate::adapter_sensors::SensorRoiRect>,
        frame_override: Option<(&[u8], u32, u32)>,
        now_ms: u64,
    ) -> String {
        use std::sync::atomic::Ordering;

        let hard_stop_latched = self.ll_hook_state.hard_stop.load(Ordering::Acquire);
        let takeover_latched = self.ll_hook_state.human_takeover.load(Ordering::Acquire);
        if self.stopped || self.paused || hard_stop_latched || takeover_latched {
            if hard_stop_latched {
                self.dispatch_supervisor.stop(now_ms as f64);
            } else if takeover_latched {
                // AGENTS.md NORMAL mode: human input is an implicit pause, not the operator
                // latch. `guarded_resume` clears the hook flag after quiet and a countdown; the
                // `observe` below then returns the supervisor to Running. Latching here left
                // status reporting `ExplicitlyPaused` after dispatch had already resumed.
                self.dispatch_supervisor.implicit_pause(
                    maelstrom_core::dispatch_supervisor::PauseTrigger::MouseActivity,
                    now_ms as f64,
                );
            }
            self.emergency_release_live_inputs();
            let lease_released = self.lease.take().is_some();
            return serde_json::json!({
                "ok": false,
                "halted": true,
                "lease_released": lease_released,
                "error": "host-halted-or-ll-takeover",
            })
            .to_string();
        }
        // No latch is set: let an implicit pause advance through its quiet window and countdown.
        // A no-op while Running, under an explicit latch, or in SAFE mode.
        self.dispatch_supervisor
            .observe(now_ms as f64, true, self.recovery_notice_exists());

        #[cfg(windows)]
        let grabbed_wgc_frame = if frame_override.is_none() {
            self.wgc_capturer
                .as_ref()
                .and_then(|c| c.try_grab_shared_frame().ok().flatten())
        } else {
            None
        };

        let active_frame: Option<(&[u8], u32, u32)> = if let Some(ov) = frame_override {
            Some(ov)
        } else {
            #[cfg(windows)]
            {
                grabbed_wgc_frame
                    .as_ref()
                    .map(|f| (f.bgra.as_slice(), f.width, f.height))
            }
            #[cfg(not(windows))]
            {
                None
            }
        };

        // 1. Measure actual baseline latency (frame pool + foveated sensors) using the injected
        //    monotonic microsecond clock when available (never fabricating a constant 500 us; E-015c).
        let timings_measured = self.host_clock_us.is_some();
        let baseline_start_us = self.read_host_clock_us();
        let mut tick_budget = maelstrom_core::anytime_budget::AnytimeTickBudget::new(
            self.autoscale_plan.tick_budget_us,
        );

        // 2. Publish active frame through the bounded zero-clone LoanedFramePool.
        let loaned_frame =
            active_frame.and_then(|(bgra, w, h)| self.frame_pool.try_publish_frame(w, h, bgra));
        let pooled_frame_ref: Option<(&[u8], u32, u32)> = loaned_frame
            .as_ref()
            .map(|f| (f.bytes.as_slice(), f.width, f.height));

        let tick_sensor_report =
            if let Some((manifest, calib_raw)) = self.cached_or_load_selected_pack() {
                pooled_frame_ref.map(|(bgra, w, h)| {
                    if rois.is_empty() {
                        // Measured GUI scale (six small hotbar scans per tick), size-derived
                        // when the pack has no hotbar or nothing is detected.
                        let auto_rois = calib_raw
                            .as_deref()
                            .and_then(|raw| {
                                crate::hud_scale::resolve_hud_rois(raw, bgra, w, h, None)
                                    .ok()
                                    .map(|(r, _)| r)
                            })
                            .unwrap_or_default();
                        self.foveated_sensors
                            .evaluate_tick(&manifest, &auto_rois, bgra, w, h, now_ms)
                    } else {
                        self.foveated_sensors
                            .evaluate_tick(&manifest, rois, bgra, w, h, now_ms)
                    }
                })
            } else {
                None
            };
        let readings = tick_sensor_report.as_ref().map(|r| &r.readings);
        let skeleton = self.step_skeleton(readings, now_ms);
        let baseline_us = match (baseline_start_us, self.read_host_clock_us()) {
            (Some(s), Some(e)) => e.saturating_sub(s).min(u32::MAX as u64) as u32,
            _ => 0,
        };
        tick_budget.commit_safe_baseline(baseline_us);

        self.step_counter += 1;
        let op_id = format!("tick-{}", self.step_counter);
        let audio_ring_len = self.audio_ring.lock().map(|g| g.len()).unwrap_or(0);

        // 3. Gate optional closed-loop organ refinement strictly through PGS slack using real
        //    measured microsecond timings, discarding late refinements on budget overrun (E-015c).
        let est_p99 = self.pgs_closed_loop.p99_us();
        let closed_loop = if tick_budget.can_admit_stage(est_p99) {
            let cl_start_us = self.read_host_clock_us();
            let cl_out = self.step_closed_loop_organs(pooled_frame_ref, audio_ring_len, now_ms);
            let actual_us = match (cl_start_us, self.read_host_clock_us()) {
                (Some(s), Some(e)) => {
                    let measured = e.saturating_sub(s).min(u32::MAX as u64) as u32;
                    self.pgs_closed_loop.record_us(measured);
                    measured
                }
                _ => 0,
            };
            if tick_budget.evaluate_stage("closed_loop_organs", est_p99, actual_us) {
                Some(cl_out)
            } else {
                None
            }
        } else {
            let _ = tick_budget.evaluate_stage("closed_loop_organs", est_p99, 0);
            None
        };

        // 4. Honest multi-view agreement check on a shared discrete fact (P-17 / E-015c):
        //    compares manifest OCR `hud.prompt_text` from this frame against the resident
        //    UI-tree prompt (`UiTree`) with distinct source observation IDs and <= 250 ms
        //    capture skew. Fails closed as `Unknown` when either view is absent, stale,
        //    unattributed (`provider_present == false`), or conflicting.
        let multiview_verdict = evaluate_tick_prompt_multiview(
            readings,
            loaned_frame.as_ref().map(|f| f.frame_seq),
            self.data_server.categorized.ui_tree_prompt(),
            self.step_counter,
            now_ms,
        );

        // Reclaim loaned frame slot cleanly at tick end (zero allocation on next tick).
        if let Some(frame) = loaned_frame {
            let _ = self.frame_pool.try_recycle(frame);
        }
        let frame_pool_stats = serde_json::json!({
            "allocation_count": self.frame_pool.allocation_count(),
            "reuse_count": self.frame_pool.reuse_count(),
            "dropped_frames": self.frame_pool.dropped_frames(),
            "high_water_bytes": self.frame_pool.high_water_bytes(),
        });

        match self
            .scheduler
            .record_lightweight_tick(self.step_counter, now_ms)
        {
            Ok(state) => serde_json::json!({
                "ok": true,
                "operation_id": op_id,
                "state": state,
                "audio_ring_len": audio_ring_len,
                "readings": readings,
                "foveated": tick_sensor_report.as_ref().map(|r| serde_json::json!({
                    "active_sectors": r.active_sectors,
                    "savings_permille": r.savings_permille,
                    "roi_reads": r.roi_reads,
                    "cached_reused": r.cached_reused,
                    "budget_throttled": r.budget_throttled,
                    "hysteresis_gates": r.hysteresis_gates,
                })),
                "skeleton": skeleton,
                "closed_loop": closed_loop,
                "timings_measured": timings_measured,
                "anytime_budget": tick_budget,
                "multiview_verdict": multiview_verdict,
                "frame_pool": frame_pool_stats,
            })
            .to_string(),
            Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
        }
    }
}

/// Evaluates `UQ-DAAAM` multi-view agreement for one host tick on the shared discrete prompt fact:
/// - `SensorViewKind::Ocr`: manifest `"hud.prompt_text"` text reading from the current pooled frame.
/// - `SensorViewKind::UiTree`: `CategorizedDataStore::ui_tree_prompt`, which excludes the host's
///   own screen sensors so OCR can never confirm itself.
///
/// Fails closed (`MultiViewVerdict::Unknown`) unless both independent modalities report the exact
/// same trimmed prompt text from distinct source observations within `max_capture_skew_ms` (250 ms).
fn evaluate_tick_prompt_multiview(
    readings: Option<&std::collections::BTreeMap<String, crate::adapter_sensors::SensorFactValue>>,
    frame_seq: Option<u64>,
    ui_tree: Option<(&str, &maelstrom_core::data_service::ObservationIdentity)>,
    step_counter: u64,
    now_ms: u64,
) -> maelstrom_core::multiview_agreement::MultiViewVerdict {
    use maelstrom_core::multiview_agreement::{
        evaluate_multiview_agreement_with_policy, MultiViewAgreementPolicy, SensorViewKind,
        SensorViewObservation,
    };

    let mut views = Vec::new();
    if let (Some(map), Some(seq)) = (readings, frame_seq) {
        if let Some(crate::adapter_sensors::SensorFactValue::Text(prompt)) =
            map.get("hud.prompt_text")
        {
            let trimmed = prompt.trim();
            if !trimmed.is_empty() {
                views.push(SensorViewObservation {
                    view: SensorViewKind::Ocr,
                    value_label: trimmed.to_string(),
                    revision: step_counter,
                    session_id: Some(String::from("host-session")),
                    capture_ms: Some(now_ms),
                    source_observation_id: Some(format!("frame-{seq}")),
                });
            }
        }
    }
    if let Some((prompt, id)) = ui_tree {
        let trimmed = prompt.trim();
        let obs_id = id.observation_id.trim();
        if !trimmed.is_empty() && id.provider_present && !obs_id.is_empty() && id.captured_ms > 0 {
            let provider = id.provider_id.trim();
            views.push(SensorViewObservation {
                view: SensorViewKind::UiTree,
                value_label: trimmed.to_string(),
                revision: step_counter,
                session_id: Some(String::from("host-session")),
                capture_ms: Some(id.captured_ms),
                source_observation_id: Some(format!("provider:{provider}:{obs_id}")),
            });
        }
    }

    let policy = MultiViewAgreementPolicy {
        min_distinct_views: 2,
        require_distinct_source_observations: true,
        ..MultiViewAgreementPolicy::default()
    };
    evaluate_multiview_agreement_with_policy(&views, &policy)
}

fn parse_ui_detection_boxes(
    raw: Option<&serde_json::Value>,
) -> Vec<maelstrom_reflex::onnx_detector::UiDetectionBox> {
    let Some(arr) = raw.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .map(|d| maelstrom_reflex::onnx_detector::UiDetectionBox {
            class_id: d.get("class_id").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
            cx: d.get("cx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            cy: d.get("cy").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            width: d.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            height: d.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            confidence: d.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        })
        .collect()
}

/// Parsed typed summary of a `RustJobDeckHost` `"hardware-profile"` or `"host-tick"` response
/// (`PROP-RUST-UI-01`, keeps `maelstrom-ide` free of direct `serde_json` dependency).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct HostRuntimeHealthSummary {
    pub resource_tier: String,
    pub gpu_name: String,
    pub target_capture_hz: u32,
    pub vram_budget_mib: u64,
    pub tick_slack_us: u32,
    pub late_discards: usize,
    pub multiview_status: String,
    pub pool_reuses: u64,
    pub pool_dropped_frames: u64,
    pub pool_high_water_bytes: usize,
}

/// Parses a `RustJobDeckHost` `"hardware-profile"` JSON response into typed health fields.
pub fn parse_hardware_profile_response(raw_json: &str) -> Option<HostRuntimeHealthSummary> {
    let v: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    if !v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
        return None;
    }
    let mut out = HostRuntimeHealthSummary::default();
    if let Some(hw) = v.get("hardware") {
        if let Some(gpu) = hw.get("gpu_name").and_then(|s| s.as_str()) {
            out.gpu_name = gpu.to_string();
        }
    }
    if let Some(plan) = v.get("autoscale_plan") {
        if let Some(tier) = plan.get("tier").and_then(|s| s.as_str()) {
            out.resource_tier = tier.to_string();
        }
        out.target_capture_hz = plan
            .get("target_capture_hz")
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32;
        out.vram_budget_mib = plan
            .get("vram_budget_mib")
            .and_then(|n| n.as_u64())
            .unwrap_or(0);
    }
    Some(out)
}

/// Parses a `RustJobDeckHost` `"host-tick"` JSON response into typed health fields.
pub fn parse_host_tick_health_response(raw_json: &str) -> Option<HostRuntimeHealthSummary> {
    let v: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    if !v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
        return None;
    }
    let mut out = HostRuntimeHealthSummary::default();
    if let Some(b) = v.get("anytime_budget") {
        let total = b
            .get("total_budget_us")
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32;
        let elapsed = b.get("elapsed_us").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
        out.tick_slack_us = total.saturating_sub(elapsed);
        out.late_discards = b.get("late_discards").and_then(|n| n.as_u64()).unwrap_or(0) as usize;
    }
    if let Some(mv) = v.get("multiview_verdict") {
        if mv.get("Confirmed").is_some() {
            out.multiview_status = "Confirmed".into();
        } else if mv.get("Unknown").is_some() {
            out.multiview_status = "Unknown".into();
        }
    }
    if let Some(fp) = v.get("frame_pool") {
        out.pool_reuses = fp.get("reuse_count").and_then(|n| n.as_u64()).unwrap_or(0);
        out.pool_dropped_frames = fp
            .get("dropped_frames")
            .and_then(|n| n.as_u64())
            .unwrap_or(0);
        out.pool_high_water_bytes = fp
            .get("high_water_bytes")
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as usize;
    }
    Some(out)
}

/// Parses a `RustJobDeckHost` `"mpck-inspect-routines"` JSON response into typed counts
/// (`(build_spec_count, pinned_table_count)`) for `maelstrom-ide` without adding `serde_json`.
pub fn parse_mpck_routines_summary(raw_json: &str) -> Option<(usize, usize)> {
    let v: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    if !v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
        return None;
    }
    let routines = v.get("routines")?;
    let specs = routines
        .get("build_specs")
        .and_then(|a| a.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let tables = routines
        .get("data_table_digests")
        .and_then(|o| o.as_object())
        .map(|o| o.len())
        .unwrap_or(0);
    Some((specs, tables))
}

/// Typed episode summary parsed from `RustJobDeckHost` `"replay-export-timeline"` response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEpisodeSummary {
    pub episode_id: String,
    pub workspace_slug: String,
    pub outcome: String,
    pub ach_hypothesis: Option<String>,
    pub pinned_golden: bool,
}

/// Parses `"replay-export-timeline"` JSON into typed [`TimelineEpisodeSummary`] items for Studio.
pub fn parse_episode_timeline_response(raw_json: &str) -> Option<Vec<TimelineEpisodeSummary>> {
    let v: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    if !v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
        return None;
    }
    if let Some(arr) = v.get("episodes").and_then(|e| e.as_array()) {
        let mut out = Vec::with_capacity(arr.len());
        for ep in arr {
            out.push(TimelineEpisodeSummary {
                episode_id: ep.get("episode_id")?.as_str()?.to_string(),
                workspace_slug: ep
                    .get("workspace_slug")
                    .and_then(|s| s.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                outcome: ep
                    .get("outcome")
                    .and_then(|s| s.as_str())
                    .unwrap_or("Unknown")
                    .to_string(),
                ach_hypothesis: ep
                    .get("ach_hypothesis")
                    .and_then(|s| s.as_str())
                    .map(str::to_string),
                pinned_golden: ep
                    .get("pinned_golden")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false),
            });
        }
        return Some(out);
    }
    if let Some(jsonl) = v.get("timeline_jsonl").and_then(|s| s.as_str()) {
        let mut out = Vec::new();
        for line in jsonl.lines().filter(|l| !l.trim().is_empty()) {
            let row: serde_json::Value = match serde_json::from_str(line) {
                Ok(r) => r,
                Err(_) => continue,
            };
            if row.get("channel").and_then(|c| c.as_str()) == Some("/episode/provenance") {
                if let Some(ep_id) = row.get("episode_id").and_then(|s| s.as_str()) {
                    out.push(TimelineEpisodeSummary {
                        episode_id: ep_id.to_string(),
                        workspace_slug: row
                            .get("workspace_slug")
                            .and_then(|s| s.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        outcome: row
                            .get("outcome")
                            .and_then(|s| s.as_str())
                            .unwrap_or("Unknown")
                            .to_string(),
                        ach_hypothesis: row
                            .get("ach_hypothesis")
                            .and_then(|s| s.as_str())
                            .map(str::to_string),
                        pinned_golden: row
                            .get("pinned_golden")
                            .and_then(|b| b.as_bool())
                            .unwrap_or(false),
                    });
                }
            }
        }
        return Some(out);
    }
    None
}

/// Parsed typed summary of a `RustJobDeckHost` `"status"` / `"state"` JSON response (`PROP-RUST-UI-01`).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct HostStatusSummary {
    pub ok: bool,
    pub mode: String,
    pub connected_hwnd: Option<u64>,
    pub selected_workspace: Option<String>,
    pub lease_owner: Option<String>,
    pub paused: bool,
    pub stopped: bool,
    pub deck_len: usize,
    pub steps_executed: u64,
    pub reconciled_interrupted_count: usize,
    pub damaged_journal_count: usize,
}

/// Extracts and validates an optional caller idempotency key from either `"request_id"`
/// (snake_case, Rust host convention) or `"requestId"` (camelCase, `JobDeckWire`/MCP convention).
/// Fails closed if either field is non-string/invalid or if both are supplied with different values.
fn extract_caller_request_id(parsed: &serde_json::Value) -> Result<Option<&str>, String> {
    let parse_field = |key: &str| -> Result<Option<&str>, String> {
        match parsed.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => {
                crate::operation_scheduler::validate_request_id(s).map(Some)
            }
            Some(_) => Err(format!("invalid {key}: expected string")),
        }
    };
    let snake = parse_field("request_id")?;
    let camel = parse_field("requestId")?;
    match (snake, camel) {
        (Some(a), Some(b)) if a != b => {
            Err("conflicting request_id and requestId fields in request".into())
        }
        (Some(a), _) => Ok(Some(a)),
        (None, Some(b)) => Ok(Some(b)),
        (None, None) => Ok(None),
    }
}

/// Typed outcome of a keyed `"step"` pipe request executed through
/// [`execute_keyed_step_with_retry`] (`P-21`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KeyedStepOutcome {
    Completed {
        operation_id: String,
        request_id: String,
        state: String,
        replayed: bool,
    },
    ReconciliationRequired {
        operation_id: Option<String>,
        request_id: String,
        state: Option<String>,
        error: String,
    },
    Rejected {
        request_id: String,
        error: String,
    },
    TransportUnconfirmed {
        request_id: String,
        attempts: usize,
        last_error: String,
    },
}

/// Sends a keyed `"step"` command over an arbitrary request/reply transport, retrying ONLY on
/// transport errors (`Err`) while retaining the exact same `request_id` (`P-21`).
///
/// Never allocates a fresh key on retry and never retries after any confirmed host reply
/// (`Completed`, `ReconciliationRequired`, or `Rejected`).
pub fn execute_keyed_step_with_retry<F>(
    request_id: &str,
    max_attempts: usize,
    mut send: F,
) -> Result<KeyedStepOutcome, String>
where
    F: FnMut(&str) -> Result<String, String>,
{
    let key = crate::operation_scheduler::validate_request_id(request_id)?;
    if max_attempts == 0 || max_attempts > 8 {
        return Err("max_attempts must be 1..=8".into());
    }
    let payload = serde_json::json!({
        "command": "step",
        "request_id": key,
    })
    .to_string();

    let mut last_transport_err = String::new();
    for attempt in 1..=max_attempts {
        match send(&payload) {
            Ok(raw) => {
                let v: serde_json::Value = serde_json::from_str(&raw)
                    .map_err(|e| format!("invalid step reply json: {e}"))?;
                if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
                    let op_id = v
                        .get("operation_id")
                        .and_then(|s| s.as_str())
                        .ok_or_else(|| "step reply missing operation_id".to_string())?
                        .to_string();
                    let state = v
                        .get("state")
                        .and_then(|s| s.as_str())
                        .unwrap_or("unknown")
                        .to_string();
                    let replayed = v.get("replayed").and_then(|b| b.as_bool()).unwrap_or(false);
                    return Ok(KeyedStepOutcome::Completed {
                        operation_id: op_id,
                        request_id: key.to_string(),
                        state,
                        replayed,
                    });
                }
                let err = v
                    .get("error")
                    .and_then(|s| s.as_str())
                    .unwrap_or(raw.as_str())
                    .to_string();
                if v.get("reconciliation_required").and_then(|b| b.as_bool()) == Some(true) {
                    return Ok(KeyedStepOutcome::ReconciliationRequired {
                        operation_id: v
                            .get("operation_id")
                            .and_then(|s| s.as_str())
                            .map(ToString::to_string),
                        request_id: key.to_string(),
                        state: v
                            .get("state")
                            .and_then(|s| s.as_str())
                            .map(ToString::to_string),
                        error: err,
                    });
                }
                return Ok(KeyedStepOutcome::Rejected {
                    request_id: key.to_string(),
                    error: err,
                });
            }
            Err(err) => {
                last_transport_err = err;
                if attempt == max_attempts {
                    return Ok(KeyedStepOutcome::TransportUnconfirmed {
                        request_id: key.to_string(),
                        attempts: attempt,
                        last_error: last_transport_err,
                    });
                }
            }
        }
    }
    Ok(KeyedStepOutcome::TransportUnconfirmed {
        request_id: key.to_string(),
        attempts: max_attempts,
        last_error: last_transport_err,
    })
}

/// Parses a `RustJobDeckHost` `"status"` JSON response without requiring callers (such as `maelstrom-ide`)
/// to depend directly on `serde_json`.
pub fn parse_host_status_response(raw_json: &str) -> Option<HostStatusSummary> {
    let v: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
    if !ok {
        return None;
    }
    Some(HostStatusSummary {
        ok,
        mode: v
            .get("mode")
            .and_then(|s| s.as_str())
            .unwrap_or("observe")
            .to_string(),
        connected_hwnd: v.get("connected_hwnd").and_then(|h| h.as_u64()),
        selected_workspace: v
            .get("selected_workspace")
            .and_then(|s| s.as_str())
            .map(ToString::to_string),
        lease_owner: v
            .get("lease_owner")
            .and_then(|s| s.as_str())
            .map(ToString::to_string),
        paused: v.get("paused").and_then(|b| b.as_bool()).unwrap_or(false),
        stopped: v.get("stopped").and_then(|b| b.as_bool()).unwrap_or(false),
        deck_len: v.get("deck_len").and_then(|n| n.as_u64()).unwrap_or(0) as usize,
        steps_executed: v
            .get("steps_executed")
            .and_then(|n| n.as_u64())
            .unwrap_or(0),
        reconciled_interrupted_count: v
            .get("reconciled_interrupted_count")
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as usize,
        damaged_journal_count: v
            .get("damaged_journal_count")
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as usize,
    })
}

/// Parsed typed summary of a `RustJobDeckHost` `"ll-hook-status"` JSON response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LlHookStatusSummary {
    pub human_takeover: bool,
    pub hard_stop: bool,
    pub exempt_tag: u64,
    /// False when no hooks feed the latches, so `false` latches do not mean "no takeover".
    pub hooks_attached: bool,
}

/// Parses a `RustJobDeckHost` `"ll-hook-status"` JSON response fail-closed: requires `ok == true`
/// and explicit boolean `human_takeover` and `hard_stop` fields (never defaulting missing latches
/// to `false`).
pub fn parse_ll_hook_status_response(raw_json: &str) -> Result<LlHookStatusSummary, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid ll-hook-status json: {e}"))?;
    let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
    if !ok {
        let err = v.get("error").and_then(|s| s.as_str()).unwrap_or(raw_json);
        return Err(err.to_string());
    }
    let human_takeover = v
        .get("human_takeover")
        .and_then(|b| b.as_bool())
        .ok_or_else(|| "ll-hook-status missing boolean human_takeover".to_string())?;
    let hard_stop = v
        .get("hard_stop")
        .and_then(|b| b.as_bool())
        .ok_or_else(|| "ll-hook-status missing boolean hard_stop".to_string())?;
    let exempt_tag = v.get("exempt_tag").and_then(|n| n.as_u64()).unwrap_or(0);
    Ok(LlHookStatusSummary {
        human_takeover,
        hard_stop,
        exempt_tag,
        hooks_attached: v
            .get("hooks_attached")
            .and_then(|b| b.as_bool())
            .unwrap_or(false),
    })
}

/// Parses a `RustJobDeckHost` `"ll-hook-reset"` JSON response fail-closed: requires `ok == true`
/// and `reset == true`, surfacing host errors (such as `"stopped-latch-active"`) verbatim.
pub fn parse_ll_hook_reset_response(raw_json: &str) -> Result<(), String> {
    let v: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid ll-hook-reset json: {e}"))?;
    let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
    if !ok {
        let err = v.get("error").and_then(|s| s.as_str()).unwrap_or(raw_json);
        return Err(err.to_string());
    }
    if v.get("reset").and_then(|b| b.as_bool()) != Some(true) {
        return Err("ll-hook-reset response missing reset=true confirmation".to_string());
    }
    Ok(())
}

/// Extracts workspace slugs from a `RustJobDeckHost` `"workspaces"` JSON response.
pub fn parse_host_workspaces_response(raw_json: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };
    v.get("workspaces")
        .and_then(|arr| arr.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Discovers local game workspaces (`<games_dir>/<slug>/manifest.json`) sorted alphabetically.
pub fn discover_local_workspaces(games_dir: &Path) -> Vec<String> {
    let mut slugs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(games_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join("manifest.json").is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    slugs.push(name.to_string());
                }
            }
        }
    }
    slugs.sort();
    slugs
}

/// Routes a read-only `JobDeckWire` JSON command (`capabilities`, `state`, `snapshot`, `catalog`, `ping`).
pub fn route_deck_command(request_json: &str) -> String {
    let parsed: serde_json::Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => {
            return serde_json::json!({
                "schemaVersion": WIRE_SCHEMA_VERSION,
                "ok": false,
                "error": format!("invalid-json: {e}")
            })
            .to_string()
        }
    };
    let cmd = parsed
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match cmd.as_str() {
        "ping" => serde_json::json!({
            "schemaVersion": WIRE_SCHEMA_VERSION,
            "ok": true,
            "error": null,
            "pong": true,
            "host": "maelstrom-platform"
        })
        .to_string(),
        "capabilities" => serde_json::json!({
            "schemaVersion": WIRE_SCHEMA_VERSION,
            "ok": true,
            "error": null,
            "host": "maelstrom-platform",
            "commands": ["ping", "capabilities", "state", "snapshot", "catalog"],
            "result": {
                "schemaVersion": WIRE_SCHEMA_VERSION,
                "host": "maelstrom-platform",
                "commands": ["ping", "capabilities", "state", "snapshot", "catalog"],
                "liveQualified": false,
            }
        })
        .to_string(),
        "state" => serde_json::json!({
            "schemaVersion": WIRE_SCHEMA_VERSION,
            "ok": true,
            "error": null,
            "state": "idle",
            "mode": "observe",
            "result": {
                "state": "idle",
                "mode": "observe"
            }
        })
        .to_string(),
        "snapshot" => serde_json::json!({
            "schemaVersion": WIRE_SCHEMA_VERSION,
            "ok": true,
            "error": null,
            "result": {
                "connected": false,
                "facts": null,
                "aliases": [],
                "unavailable": BRIDGE_FACT_IDS,
                "freshnessSeconds": 2,
                "note": "Absent readings are unknown. No vitals or context facts are inferred from defaults."
            },
            "snapshot": { "schemaVersion": WIRE_SCHEMA_VERSION, "host": "maelstrom-platform" }
        })
        .to_string(),
        "catalog" => serde_json::json!({
            "schemaVersion": WIRE_SCHEMA_VERSION,
            "ok": true,
            "error": null,
            "cards": [],
            "result": { "cards": [] }
        })
        .to_string(),
        _ => serde_json::json!({
            "schemaVersion": WIRE_SCHEMA_VERSION,
            "ok": false,
            "error": format!("unsupported-command:{cmd}")
        })
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn request_rois_follow_the_measured_hud_scale_when_the_frame_is_given() {
        use crate::adapter_sensors::parse_hud_calib_rois;
        use crate::hud_scale::tests::{background, draw_hotbar, CALIB, H, W};
        let roi3 = parse_hud_calib_rois(CALIB, W, H, Some(3)).unwrap()["hud.hotbar"];
        let mut frame = background();
        draw_hotbar(&mut frame, roi3);
        let req = serde_json::json!({ "hud_calib": CALIB });
        let measured = sensor_rois_from_request(&req, W, H, Some(&frame)).unwrap();
        assert_eq!(measured["hud.hotbar"], roi3);
        let size_derived = sensor_rois_from_request(&req, W, H, None).unwrap();
        assert_eq!(
            size_derived,
            parse_hud_calib_rois(CALIB, W, H, None).unwrap()
        );
        // An explicit ui_scale still wins over the frame.
        let pinned = serde_json::json!({ "hud_calib": CALIB, "ui_scale": 2 });
        let explicit = sensor_rois_from_request(&pinned, W, H, Some(&frame)).unwrap();
        assert_eq!(
            explicit,
            parse_hud_calib_rois(CALIB, W, H, Some(2)).unwrap()
        );
    }

    /// A host whose clock advances 50 ms per read and whose live input goes to a mock that
    /// reports `fg` as the foreground window.
    fn resume_test_host(
        dir: &std::path::Path,
        fg: Option<u64>,
    ) -> (
        RustJobDeckHost,
        std::sync::Arc<crate::ll_input_hooks::LlHookSharedState>,
    ) {
        let mock = std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
        mock.set_foreground(fg);
        let t = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let host = RustJobDeckHost::open(dir, None, None, 0)
            .unwrap()
            .with_monotonic_clock(move || t.fetch_add(50, std::sync::atomic::Ordering::Relaxed))
            .with_live_backend(mock);
        let st = host.ll_hook_state();
        (host, st)
    }

    #[test]
    fn measured_step_needs_a_receipt_file_and_sends_nothing_without_a_start_position() {
        let dir = tempfile::tempdir().unwrap();
        let mock = std::sync::Arc::new(crate::safe_input_actuator::MockRawBackend::default());
        let mut host = RustJobDeckHost::open(dir.path(), None, None, 0)
            .unwrap()
            .with_live_backend(mock.clone());
        let mut call = |cmd: serde_json::Value| -> serde_json::Value {
            serde_json::from_str(&host.handle_command(&cmd.to_string(), 10)).unwrap()
        };
        let out = call(serde_json::json!({ "command": "measured-step", "step_id": "s1" }));
        assert_eq!(out["error"], "receipts_path required");
        let receipts = dir.path().join("steps.jsonl");
        let step = serde_json::json!({
            "command": "measured-step", "step_id": "s1", "hwnd": 0x42,
            "receipts_path": receipts.to_string_lossy(),
        });
        // No lease: refused before anything is written.
        let out = call(step.clone());
        assert!(
            out["error"].as_str().unwrap().contains("held lease"),
            "{out}"
        );
        assert!(!receipts.exists());
        assert_eq!(
            call(serde_json::json!({ "command": "lease-acquire", "owner": "t" }))["ok"],
            true
        );
        let out = call(step);
        // No capture open: the start read fails, the step closes before dispatch.
        assert_eq!(out["phase"], "aborted_before_dispatch", "{out}");
        assert!(mock.recorded_events().is_empty());
        let log = crate::measured_step::StepReceiptLog::new(&receipts);
        let recs = log.records().unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0]["phase"], "aborted_before_dispatch");
    }

    #[test]
    fn normal_mode_resumes_after_quiet_with_the_target_in_front() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        let (host, st) = resume_test_host(dir.path(), Some(0x42));
        // Nothing latched: no wait.
        assert_eq!(host.guarded_resume(0x42, &serde_json::json!({})), Ok(false));
        // Mouse movement and a key press (the owner relaying a message) pause, then resume.
        st.record_mouse(0);
        st.record_keyboard(0x41, 0);
        assert_eq!(host.guarded_resume(0x42, &serde_json::json!({})), Ok(true));
        assert!(!st.human_takeover.load(Ordering::Acquire));
        assert!(!st.explicit_takeover.load(Ordering::Acquire));
    }

    #[test]
    fn hard_stop_safe_mode_lost_focus_and_no_clock_never_resume() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        // Escape is terminal.
        let (host, st) = resume_test_host(dir.path(), Some(0x42));
        st.record_keyboard(crate::ll_input_hooks::VK_ESCAPE, 0);
        assert!(host.guarded_resume(0x42, &serde_json::json!({})).is_err());
        assert!(st.hard_stop.load(Ordering::Acquire));
        // SAFE never resumes, and leaves the latch set.
        let dir2 = tempfile::tempdir().unwrap();
        let (host, st) = resume_test_host(dir2.path(), Some(0x42));
        st.record_mouse(0);
        assert!(host
            .guarded_resume(0x42, &serde_json::json!({ "resume": "safe" }))
            .is_err());
        assert!(st.human_takeover.load(Ordering::Acquire));
        // The target never comes back to the front: refused within the budget.
        let dir3 = tempfile::tempdir().unwrap();
        let (host, st) = resume_test_host(dir3.path(), Some(0x99));
        st.record_mouse(0);
        assert!(host
            .guarded_resume(0x42, &serde_json::json!({ "wait_for_focus_ms": 2_000 }))
            .is_err());
        // Without an injected clock the host cannot time a quiet period, so it refuses.
        let dir4 = tempfile::tempdir().unwrap();
        let bare = RustJobDeckHost::open(dir4.path(), None, None, 0).unwrap();
        bare.ll_hook_state().record_mouse(0);
        assert!(bare.guarded_resume(0x42, &serde_json::json!({})).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn inventory_reaches_context_subscriber_and_disappears_with_provider() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = RustJobDeckHost::open(dir.path(), None, None, 0).unwrap();
        let mut call = |cmd: serde_json::Value| -> serde_json::Value {
            serde_json::from_str(&host.handle_command(&cmd.to_string(), 10)).unwrap()
        };
        let poll =
            serde_json::json!({"command":"data-poll-subscriber","subscriber_id":"inventory"});
        call(
            serde_json::json!({"command":"data-subscribe","subscriber_id":"inventory","topic_mask":1}),
        );
        call(poll.clone());
        let inventory = serde_json::json!({"container_id":"bag","capacity":3,"selected_slot":1,
            "slots":[{"index":0,"item":null},{"index":1,"item":{"item_id":"table","count":1}}]});
        let mut request = serde_json::json!({"command":"data-ingest-adapter-snapshot",
            "snapshot":{"identity":{"game_id":"fixture","observation_id":"a","provider_id":"bag-reader",
            "provider_present":true,"captured_ms":1},"inventory":inventory}});
        assert_eq!(call(request.clone())["ok"], true);
        let delivered = call(poll.clone());
        assert_eq!(delivered["delivered_count"], 1);
        let context = &delivered["notifications"][0]["context"];
        assert_eq!(context["inventory"], inventory);
        assert_eq!(context["inventory_source"]["observation_id"], "a");
        let snap = &mut request["snapshot"];
        snap["identity"]["provider_present"] = false.into();
        snap["identity"]["captured_ms"] = 2.into();
        snap["identity"]["observation_id"] = "b".into();
        snap.as_object_mut().unwrap().remove("inventory");
        assert_eq!(call(request)["ok"], true);
        let cleared = call(poll);
        assert_eq!(cleared["delivered_count"], 1);
        assert!(cleared["notifications"][0]["context"]["inventory"].is_null());
    }
    #[test]
    fn switch_disposable_windows_reacquires_scaled_continue_and_clears_facts() {
        use serde_json::{json, Value};
        use windows::core::w;
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::*;

        struct Fixture(HWND, HWND);
        impl Drop for Fixture {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0).unwrap() };
            }
        }
        fn fixture(x: i32, width: i32) -> Fixture {
            unsafe {
                let parent = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    w!("Fixture"),
                    WS_POPUP | WS_VISIBLE,
                    x,
                    10,
                    320,
                    180,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let child = CreateWindowExW(
                    Default::default(),
                    w!("BUTTON"),
                    w!("Continue"),
                    WS_CHILD | WS_VISIBLE,
                    width / 2,
                    width / 4,
                    width,
                    width / 3,
                    Some(parent),
                    None,
                    None,
                    None,
                )
                .unwrap();
                Fixture(parent, child)
            }
        }
        let a = fixture(10, 90);
        let b = fixture(350, 135);
        let root = tempfile::tempdir().unwrap();
        let mut host = RustJobDeckHost::open(root.path(), None, None, 0).unwrap();
        let mut call = |req: Value| -> Value {
            serde_json::from_str(&host.handle_command(&req.to_string(), 1)).unwrap()
        };
        for fixture in [&a, &b, &a] {
            let hwnd = fixture.0 .0 as usize as u64;
            assert_eq!(call(json!({"command":"connect","hwnd":hwnd}))["ok"], true);
            let inspect = call(json!({"command":"ui-inspect","label":"Continue"}));
            let found = inspect["matches"].as_array().unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0]["handle"], fixture.1 .0 as usize as u64);
            let mut rect = RECT::default();
            unsafe { GetWindowRect(fixture.1, &mut rect).unwrap() };
            assert_eq!(
                found[0]["screen_bounds"],
                json!([rect.left, rect.top, rect.right, rect.bottom])
            );
            let lineage = json!({"command":"differential-lineage-eval","trace_rule_id":"ready"});
            let fresh = call(lineage.clone());
            assert_eq!(fresh["delta_log_len"], 0);
            assert!(fresh["attribution"].is_null());
            let seeded = call(json!({"command":"differential-lineage-eval",
                "register_rules":[{"rule_id":"ready","fact_key":"button","min_q16":1,"max_q16":65536}],
                "upsert_facts":[{"observation_id":"visible","fact_key":"button","value_q16":65536}]}));
            assert_eq!(seeded["delta_log_len"], 1);
            assert_eq!(call(json!({"command":"connect","hwnd":hwnd}))["ok"], true);
            assert!(call(lineage)["attribution"].is_object());
        }
    }

    #[test]
    fn preflight_rejects_invalid_window_with_or_without_explicit_fingerprint() {
        let tmp = tempfile::tempdir().expect("temporary host root");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 0).expect("open");
        let mut request = serde_json::json!({
            "command": "preflight-window",
            "hwnd": u64::MAX,
            "manifest_json": r#"{"schema_version":1,"game_id":"fixture","pack_revision":"1","game_build_fingerprint":"fixture-build"}"#
        });
        for explicit in [false, true] {
            if explicit {
                request["expected_build_fingerprint"] = serde_json::json!("fixture-build");
            }
            let reply: serde_json::Value =
                serde_json::from_str(&host.handle_command(&request.to_string(), 1)).expect("reply");
            assert_eq!(reply["ok"], false);
            assert!(reply["error"]
                .as_str()
                .is_some_and(|e| e.contains("unable to sample")));
        }
    }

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
        assert!(host
            .handle_command(r#"{"command":"stop"}"#, 105)
            .contains(r#""stopped":true"#));
        assert!(host
            .handle_command(r#"{"command":"resume"}"#, 106)
            .contains("stopped-latch-active"));
        assert!(host
            .handle_command(r#"{"command":"step"}"#, 107)
            .contains("host-paused-or-stopped"));
    }

    #[test]
    fn rust_job_deck_host_handles_lease_ll_hook_audio_and_adapter_sensors() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let games_dir = tmp.path().join("games");
        let mc_dir = games_dir.join("minecraft");
        std::fs::create_dir_all(&mc_dir).expect("mkdir");
        std::fs::write(
            mc_dir.join("manifest.json"),
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "game_build_fingerprint": "auto",
                "provides_data": {
                    "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hearts", "orientation": "horizontal" }
                }
            }"#,
        )
        .expect("write manifest");

        let mut host = RustJobDeckHost::open(tmp.path(), Some(games_dir), None, 200).expect("open");

        // Adapter select with require_live_ready fails closed on "auto" fingerprint; non-strict succeeds.
        let strict_sel = host.handle_command(
            r#"{"command":"adapter-select","slug":"minecraft","require_live_ready":true}"#,
            201,
        );
        assert!(strict_sel.contains(r#""ok":false"#) && strict_sel.contains("auto"));
        let sel = host.handle_command(r#"{"command":"adapter-select","slug":"minecraft"}"#, 202);
        assert!(sel.contains(r#""ok":true"#) && sel.contains(r#""live_ready":false"#));

        // Evaluate bar-gauge sensor over a 4x2 BGRA8 frame (all bright red active pixels).
        let bgra: Vec<u8> = [0u8, 0, 220, 255].repeat(8);
        let eval_req = serde_json::json!({
            "command": "evaluate-sensors",
            "width": 4,
            "height": 2,
            "bgra": bgra,
            "rois": { "hearts": { "x": 0, "y": 0, "width": 4, "height": 2 } }
        })
        .to_string();
        let eval_resp = host.handle_command(&eval_req, 203);
        assert!(eval_resp.contains(r#""ok":true"#) && eval_resp.contains("vital.health_ratio"));

        // Lease acquire / status / release.
        let acq = host.handle_command(r#"{"command":"lease-acquire","owner":"test-suite"}"#, 204);
        assert!(acq.contains(r#""ok":true"#) && acq.contains("test-suite"));
        let st = host.handle_command(r#"{"command":"lease-status"}"#, 205);
        assert!(st.contains(r#""held":true"#));
        let rel = host.handle_command(r#"{"command":"lease-release"}"#, 206);
        assert!(rel.contains(r#""held":false"#));

        // LL hook human takeover / hard-stop Escape blocks step until reset.
        host.ll_hook_state()
            .record_keyboard(crate::ll_input_hooks::VK_ESCAPE, 0);
        let blocked = host.handle_command(r#"{"command":"step"}"#, 207);
        assert!(blocked.contains("ll-hook-takeover-or-hard-stop"));
        assert!(host
            .handle_command(r#"{"command":"ll-hook-reset"}"#, 208)
            .contains(r#""reset":true"#));
        assert!(host
            .handle_command(r#"{"command":"step"}"#, 209)
            .contains(r#""ok":true"#));

        // Audio loopback rejects PID 0 and accepts non-zero PID; capture-open rejects HWND 0.
        assert!(host
            .handle_command(r#"{"command":"audio-loopback-config","target_pid":0}"#, 210)
            .contains(r#""ok":false"#));
        assert!(host
            .handle_command(
                r#"{"command":"audio-loopback-config","target_pid":1234}"#,
                211
            )
            .contains(r#""ok":true"#));
        assert!(host
            .handle_command(r#"{"command":"capture-open","hwnd":0}"#, 212)
            .contains(r#""ok":false"#));

        // Actuation commands require lease + pinned fingerprint + pointer_locked.
        assert!(host
            .handle_command(r#"{"command":"lease-acquire","owner":"act-test"}"#, 213)
            .contains(r#""ok":true"#));
        assert!(host
            .handle_command(r#"{"command":"connect","hwnd":4096}"#, 214)
            .contains(r#""ok":true"#));
        let pinned_manifest = r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"mc-1.21.4","requires_functions":{"MoveForward":{"trigger":{"Key":87},"revision":1,"status":"Verified","provenance":"ManualSeed"}}}"#;
        let act_req = serde_json::json!({
            "command": "actuate-manifest-action",
            "action_id": "MoveForward",
            "manifest_json": pinned_manifest,
            "dry_run": true
        })
        .to_string();
        assert!(host.handle_command(&act_req, 215).contains(r#""events":2"#));
        assert!(host.handle_command(r#"{"command":"actuate-relative-look","dx":25,"dy":0,"pointer_locked":false,"foreground_verified":true,"dry_run":true}"#, 216).contains(r#""ok":false"#));
        assert!(host.handle_command(r#"{"command":"actuate-relative-look","dx":25,"dy":0,"pointer_locked":true,"foreground_verified":true,"dry_run":true}"#, 217).contains(r#""dx":25"#));
        // Steering error forwards through the same guarded relative-look path.
        assert!(host
            .handle_command(
                r#"{"command":"steer-relative-look","angle_error_rad":1.0,"px_per_deg":6.5,"max_step_px":120,"pointer_locked":true,"foreground_verified":true,"dry_run":true}"#,
                220
            )
            .contains(r#""dx":-120"#));
        assert!(host
            .handle_command(
                r#"{"command":"steer-relative-look","angle_error_rad":1.0,"pointer_locked":false,"foreground_verified":true,"dry_run":true}"#,
                221
            )
            .contains(r#""ok":false"#));
        assert!(host
            .handle_command(r#"{"command":"lease-release"}"#, 218)
            .contains(r#""held":false"#));
        assert!(host
            .handle_command(r#"{"command":"cleanup-verify"}"#, 219)
            .contains(r#""ok":true"#));

        // host-tick evaluates sensors and journals tick-N; LL takeover releases any held lease.
        let tick_req = serde_json::json!({
            "command": "host-tick",
            "width": 4,
            "height": 2,
            "bgra": bgra,
            "rois": { "hearts": { "x": 0, "y": 0, "width": 4, "height": 2 } }
        })
        .to_string();
        let tick_resp = host.handle_command(&tick_req, 220);
        assert!(
            tick_resp.contains(r#""ok":true"#)
                && tick_resp.contains("tick-")
                && tick_resp.contains("vital.health_ratio")
        );
        assert!(host
            .handle_command(r#"{"command":"lease-acquire","owner":"tick-test"}"#, 221)
            .contains(r#""ok":true"#));
        host.ll_hook_state().record_mouse(0);
        let halted = host.handle_command(r#"{"command":"host-tick"}"#, 222);
        assert!(halted.contains(r#""halted":true"#) && halted.contains(r#""lease_released":true"#));

        #[cfg(feature = "w101-builtin")]
        {
            let pet_eval = host.handle_command(
                r#"{"command":"w101-pet-dance-exit-eval","rounds_won":3,"goal":"promenade"}"#,
                223,
            );
            assert!(pet_eval.contains(r#""ok":true"#) && pet_eval.contains("ExitImmediately"));
        }

        // leaf-execute-sequence runs Verified actions and halts fail-closed on missing/Candidate.
        assert!(host
            .handle_command(r#"{"command":"ll-hook-reset"}"#, 224)
            .contains(r#""reset":true"#));
        assert!(host
            .handle_command(r#"{"command":"lease-acquire","owner":"seq-test"}"#, 225)
            .contains(r#""ok":true"#));
        let seq_req = serde_json::json!({
            "command": "leaf-execute-sequence",
            "manifest_json": pinned_manifest,
            "actions": ["MoveForward", "MissingAction"],
            "dry_run": true
        })
        .to_string();
        let seq_resp = host.handle_command(&seq_req, 226);
        assert!(
            seq_resp.contains(r#""ok":true"#)
                && seq_resp.contains("simulated")
                && seq_resp.contains("rejected")
        );

        let hook_ok = host.handle_command(
            r#"{"command":"w101-scoped-hook-dryrun","name":"ReviewedPlayerHook","expected_original_bytes":[242,15,16,64,88],"detour_bytes":[233,17,34,51,0]}"#,
            227,
        );
        assert!(hook_ok.contains(r#""verified_roundtrip":true"#));

        let autofill_ok = host.handle_command(
            r#"{"command":"autofill-skeleton","trace":{"schemaVersion":1,"gameId":"minecraft","packRevision":"mc-0.2.0","samples":[{"tMs":10,"event":{"type":"keyDown","token":"W"},"observation":{"pose":{"x":0.0,"y":0.0}}},{"tMs":500,"event":{"type":"keyUp","token":"W"},"observation":{"pose":{"x":4.0,"y":0.0}}}]}}"#,
            228,
        );
        assert!(autofill_ok.contains(r#""ok":true"#) && autofill_ok.contains("MoveForward"));

        // Release lease first, then run 1-command onboard-start -> onboard-status -> onboard-stop chain.
        let _ = host.handle_command(r#"{"command":"lease-release"}"#, 229);
        let onb_start = host.handle_command(
            r#"{"command":"onboard-start","slug":"minecraft","mode":"Observe","profile":"dry_run"}"#,
            230,
        );
        assert!(onb_start.contains(r#""ok":true"#) && onb_start.contains("in_progress"));
        let onb_status = host.handle_command(r#"{"command":"onboard-status"}"#, 231);
        assert!(onb_status.contains(r#""active":true"#));
        let onb_stop = host.handle_command(r#"{"command":"onboard-stop"}"#, 232);
        assert!(
            onb_stop.contains(r#""ok":true"#)
                && onb_stop.contains(r#""complete""#)
                && onb_stop.contains(r#""cleanup_verified":true"#)
        );

        // Bundle 2C: PLC rung dry-run pinpoints blocked contacts; watchdog-escalate enforces card whitelist.
        let plc_dry = host.handle_command(
            r#"{"command":"plc-rung-dryrun","rungs":[{"rung_index":0,"comment":"Gate","contacts":[{"Xic":{"tag":"target.foreground"}},{"Compare":{"tag":"COMBAT.PIPS","op":"GreaterEqual","threshold":4.0}}],"coils":[{"Ote":{"tag":"CMD.CAST"}}]}],"tags":{"target.foreground":1.0,"COMBAT.PIPS":2.0}}"#,
            233,
        );
        assert!(plc_dry.contains(r#""ok":true"#) && plc_dry.contains("COMBAT.PIPS"));

        // Missing required watchdog-escalate inputs must fail closed without mutating host state.
        let wd_missing = host.handle_command(r#"{"command":"watchdog-escalate"}"#, 234);
        assert!(
            wd_missing.contains(r#""ok":false"#) && wd_missing.contains("card_id"),
            "bare watchdog-escalate must fail closed: {wd_missing}"
        );
        let wd_bad_rungs = host.handle_command(
            r#"{"command":"watchdog-escalate","card_id":"nav.walk","proper_elapsed_ms":100,"ach_evidence":{"window_focused":true,"state_hash_surprise":false,"flow_stagnant":false,"audio_error_cue":false,"target_still_visible":true,"frame_latency_spike":false},"rungs":"not-an-array"}"#,
            234,
        );
        assert!(
            wd_bad_rungs.contains(r#""ok":false"#) && wd_bad_rungs.contains("invalid rungs"),
            "malformed rungs must fail closed: {wd_bad_rungs}"
        );

        let wd_esc = host.handle_command(
            r#"{"command":"watchdog-escalate","card_id":"nav.walk","proper_elapsed_ms":8000,"ach_evidence":{"window_focused":true,"state_hash_surprise":false,"flow_stagnant":true,"audio_error_cue":false,"target_still_visible":true,"frame_latency_spike":false},"valid_next_card_ids":["nav.strafe"],"safe_fallback_card_id":"safe.idle","candidate_card_id":"raw_vk_87"}"#,
            234,
        );
        assert!(
            wd_esc.contains(r#""ok":true"#)
                && wd_esc.contains("GeometrySnag")
                && wd_esc.contains("safe.idle")
                && wd_esc.contains(r#""used_safe_fallback":true"#)
        );

        // Bundle 3A: Shadow Mode disagreement bookmarking works in Observe mode (zero OS lease).
        let shadow_resp = host.handle_command(
            r#"{"command":"shadow-record","timestamp_ms":950.0,"predicted_heading_rad":0.0,"human_heading_rad":1.1}"#,
            235,
        );
        assert!(shadow_resp.contains(r#""ok":true"#) && shadow_resp.contains("bookmarks"));

        // Sovereign Multi-Radix Canvas & AI-Utility Truth Gate (never gates on model confidence).
        let mr_resp = host.handle_command(
            r#"{"command":"multi-radix-canvas","ro_updates":[{"gx":2,"gy":18,"word":1}],"rw_proposals":[{"slot":3,"word":42}],"vlm_wake_threshold":1}"#,
            236,
        );
        assert!(mr_resp.contains(r#""wake_vlm":true"#) && mr_resp.contains(r#""rw_dirty_mask":8"#));

        let util_rej = host.handle_command(
            r#"{"command":"ai-utility-adjudicate","role":"synthesize","reported_model_confidence":0.99,"schema_valid":false,"checksum_verified":true,"conservation_bounds_ok":true}"#,
            237,
        );
        assert!(util_rej.contains("rejected_schema_invalid"));

        // Tier-4 Scheduler pacing/EDF + LocalOnly egress + F12 Boss-Key atomic teardown.
        let pace_resp = host.handle_command(
            r#"{"command":"scheduler-pacing-eval","max_continuous_ms":3600000,"cooldown_ms":300000,"missed_count":3,"workflow_id":"wf1","commit_step_index":0,"commit_card_id":"step0"}"#,
            238,
        );
        assert!(
            pace_resp.contains(r#""resolved_misfires":1"#)
                && pace_resp.contains(r#""workflow_resume_step":1"#)
        );
        assert!(host
            .handle_command(
                r#"{"command":"egress-policy-check","host":"api.openai.com"}"#,
                239
            )
            .contains(r#""permitted":false"#));

        // LIFO StackResolver + 10k Ternary HDC/SOM/SDF + Differential Fact Lineage pipe roundtrips.
        let stack_resp = host.handle_command(
            r#"{"command":"card-stack-step","set_goal":{"goal_id":"g1","target_ro_mask":1,"target_ro_expected":1,"replan_count":0},"push_card":{"card_id":"c1","intent":"ui.confirm","header":{"card_id_hash":1,"ro_precondition_mask":1,"ro_precondition_expected":1,"postcondition_patch_mask":2,"pip_cost_ms":50,"watchdog_ms":400,"speed":0,"reversibility":0,"reserved":[0,0,0,0,0,0]},"anchor":null},"ro_truth_bits":1}"#,
            240,
        );
        assert!(stack_resp.contains("ReadyToActuate") && stack_resp.contains("ui.confirm"));

        let hdc_resp = host.handle_command(
            r#"{"command":"hdc-som-classify","window_signature":777,"hazard_cells":[{"gx":10,"gy":10}],"query_gx":13,"query_gy":14,"pin_node":2,"pin_deck_id":"deck.inventory"}"#,
            241,
        );
        assert!(hdc_resp.contains("deck.inventory") && hdc_resp.contains(r#""dist_sq":25"#));

        let diff_resp = host.handle_command(
            r#"{"command":"differential-lineage-eval","register_rules":[{"rule_id":"r.mana","fact_key":"vital.mana","min_q16":20000,"max_q16":65536}],"upsert_facts":[{"revision_ts_ms":242,"observation_id":"obs-9","fact_key":"vital.mana","value_q16":32768}],"counterfactual_deltas":[{"fact_key":"vital.mana","delta_q16":-20000}],"trace_rule_id":"r.mana","at_or_before_ms":300}"#,
            242,
        );
        assert!(
            diff_resp.contains("obs-9")
                && diff_resp.contains(r#""newly_disabled_rules":["r.mana"]"#)
        );

        let mpck_out = tmp.path().join("minecraft.mpck");
        let pack_req = serde_json::json!({
            "command": "mpck-pack-workspace",
            "slug": "minecraft",
            "output_path": mpck_out.to_string_lossy(),
        })
        .to_string();
        let pack_resp = host.handle_command(&pack_req, 243);
        assert!(pack_resp.contains(r#""ok":true"#) && pack_resp.contains("minecraft-cartridge"));
        let ver_req = serde_json::json!({
            "command": "mpck-verify",
            "path": mpck_out.to_string_lossy(),
        })
        .to_string();
        let ver_resp = host.handle_command(&ver_req, 244);
        assert!(ver_resp.contains("CapabilityVerified"));

        // PROP-TRACK-01 + closed-loop host-tick stitch: confirm a target track across 2 ticks,
        // then verify `host-tick` steps AER/CA/SOM/Tracker/CardStack/DiffLineage in one unified pass.
        let _ = host.handle_command(
            r#"{"command":"target-track-step","detections":[{"class_id":3,"cx":0.30,"cy":0.40,"width":0.08,"height":0.08,"confidence":0.92}],"dt_s":0.0166}"#,
            245,
        );
        let trk_resp = host.handle_command(
            r#"{"command":"target-track-step","detections":[{"class_id":3,"cx":0.32,"cy":0.40,"width":0.08,"height":0.08,"confidence":0.88}],"dt_s":0.0166,"lead_s":0.033}"#,
            246,
        );
        assert!(trk_resp.contains("Confirmed") && trk_resp.contains("lead_x"));

        let stitched_tick = host.handle_command(&tick_req, 247);
        assert!(
            stitched_tick.contains(r#""closed_loop":"#)
                && stitched_tick.contains(r#""som_verdict":"#)
                && stitched_tick.contains(r#""coast_frames":1"#)
        );

        assert!(host
            .handle_command(r#"{"command":"boss-key-f12"}"#, 248)
            .contains("SfwStrict"));
        assert!(host.is_stopped());
    }

    #[cfg(windows)]
    #[test]
    fn windows_named_pipe_server_serves_single_framed_request() {
        use std::fs::OpenOptions;
        use std::thread;

        let pipe = format!(r"\\.\pipe\maelstrom-test-{}", std::process::id());
        let server_pipe = pipe.clone();
        let handle = thread::spawn(move || {
            serve_single_named_pipe_request(&server_pipe, |req| {
                format!(r#"{{"ok":true,"echo":{req}}}"#)
            })
        });

        // Wait briefly for CreateNamedPipeW to listen.
        let mut client = None;
        for _ in 0..200 {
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

    /// Grounding pass on `qualify_pack` (0f7d0547): skipped steps never count as passed, a live
    /// run without a window fails, and slugs cannot leave `games_dir`.
    #[test]
    fn qualify_pack_fails_closed_and_separates_skipped_from_passed() {
        let games_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(games_dir), None, 0).expect("open host");
        let run = |host: &mut RustJobDeckHost, slug: &str, live: bool| -> serde_json::Value {
            serde_json::from_str(&host.qualify_pack(slug, live, None, None, None, 1))
                .expect("receipt json")
        };
        let step = |r: &serde_json::Value, name: &str| -> serde_json::Value {
            r["steps"]
                .as_array()
                .expect("steps")
                .iter()
                .find(|s| s["step"] == name)
                .cloned()
                .unwrap_or_else(|| panic!("no step {name} in {r}"))
        };

        for bad in ["../w101", "w101/../dodge", "..", ".hidden", "", r"C:\x"] {
            let r = run(&mut host, bad, false);
            assert_eq!(r["ok"], false, "slug {bad:?} accepted: {r}");
        }

        let offline = run(&mut host, "w101", false);
        assert_eq!(offline["ok"], true, "{offline}");
        assert_eq!(offline["skipped_steps"], 1, "{offline}");
        assert_eq!(
            offline["passed_steps"].as_u64().unwrap() + 1,
            offline["total_steps"].as_u64().unwrap()
        );
        let knowledge = step(&offline, "data-load-workspace-knowledge");
        assert_eq!(knowledge["detail"]["tables_loaded"], 7, "{knowledge}");
        assert_eq!(knowledge["skipped"], false);

        let dodge = run(&mut host, "dodge", false);
        let knowledge = step(&dodge, "data-load-workspace-knowledge");
        assert_eq!(knowledge["skipped"], true, "{knowledge}");
        assert_eq!(dodge["skipped_steps"], 2, "{dodge}");

        let live = run(&mut host, "w101", true);
        assert_eq!(live["ok"], false, "live without hwnd passed: {live}");
        assert_eq!(step(&live, "capture-open")["ok"], false);
        assert!(live["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["step"] != "evaluate-sensors"));
    }

    /// qualify-pack's sensor step sends the workspace hud-calib, so W101's HUD sensors resolve;
    /// with no calibration every sensor is `missing-roi` and the step fails.
    #[test]
    fn frame_step_fails_without_a_captured_frame() {
        let mut no_frame = serde_json::json!({
            "step": "capture-frame-meta", "ok": true, "skipped": false,
            "detail": { "ok": true, "has_frame": false },
        });
        fail_step_without_frame(&mut no_frame);
        assert_eq!(no_frame["ok"], false);

        let mut framed = serde_json::json!({
            "step": "capture-frame-meta", "ok": true, "skipped": false,
            "detail": { "ok": true, "has_frame": true, "width": 2033, "height": 1066 },
        });
        fail_step_without_frame(&mut framed);
        assert_eq!(framed["ok"], true);
    }

    #[test]
    fn qualify_pack_sensor_step_uses_hud_calib_and_fails_when_nothing_resolves() {
        let games_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(games_dir.clone()), None, 0).expect("open host");
        let (w, h) = (1280u32, 720u32);
        let blank_frame = vec![0u8; (w * h * 4) as usize];
        let evaluate_frame = |host: &mut RustJobDeckHost,
                              mut req: serde_json::Value,
                              pixels: &[u8]| {
            req["width"] = serde_json::json!(w);
            req["height"] = serde_json::json!(h);
            req["bgra"] = serde_json::json!(pixels);
            let detail: serde_json::Value =
                serde_json::from_str(&host.handle_command(&req.to_string(), 1)).expect("json");
            let mut step = serde_json::json!({ "step": "evaluate-sensors", "ok": detail["ok"], "detail": detail });
            fail_step_on_missing_rois(&mut step);
            step
        };

        // 1. A blank/uniform frame (absent HUD) MUST fail closed instead of reporting Ratio(0.0).
        let blank_res = evaluate_frame(
            &mut host,
            sensor_qualification_request("w101", &games_dir.join("w101"), None),
            &blank_frame,
        );
        assert_eq!(blank_res["ok"], false, "blank frame passed: {blank_res}");
        assert_eq!(
            blank_res["unresolved_sensors"]["vital.health_ratio"],
            serde_json::json!("hud-absent-uniform-roi")
        );
        assert_eq!(
            blank_res["unresolved_sensors"]["vital.mana_ratio"],
            serde_json::json!("hud-absent-uniform-roi")
        );

        // 2. Frame with visible red health orb & blue mana orb inside bottom-left W101 search ROIs
        //    passes, reports detected_orbs, and exports a bounded .bmp crop of the exact frame.
        let mut hud_frame = vec![240u8; (w * h * 4) as usize];
        let paint_disk = |buf: &mut [u8], cx: f64, cy: f64, rad: f64, bgr: (u8, u8, u8)| {
            for y in 0..h {
                for x in 0..w {
                    let dist = ((f64::from(x) - cx).powi(2) + (f64::from(y) - cy).powi(2)).sqrt();
                    let idx = ((y * w + x) * 4) as usize;
                    if dist >= rad - 1.5 && dist <= rad + 1.5 {
                        buf[idx] = 15;
                        buf[idx + 1] = 15;
                        buf[idx + 2] = 15;
                        buf[idx + 3] = 255;
                    } else if dist < rad - 1.5 {
                        buf[idx] = bgr.0;
                        buf[idx + 1] = bgr.1;
                        buf[idx + 2] = bgr.2;
                        buf[idx + 3] = 255;
                    }
                }
            }
        };
        // At 1280x720 (height-ratio 1.0): health center ~(39, 656) r=26, mana center ~(78, 676) r=19.
        paint_disk(&mut hud_frame, 39.0, 656.0, 26.0, (25, 30, 220));
        paint_disk(&mut hud_frame, 78.0, 676.0, 19.0, (225, 55, 40));

        let crop_out = tmp.path().join("hud_crop_w101.bmp");
        let calibrated = evaluate_frame(
            &mut host,
            sensor_qualification_request("w101", &games_dir.join("w101"), Some(&crop_out)),
            &hud_frame,
        );
        assert_eq!(calibrated["ok"], true, "{calibrated}");
        assert_eq!(calibrated["detail"]["width"], serde_json::json!(w));
        assert_eq!(calibrated["detail"]["height"], serde_json::json!(h));
        assert_eq!(
            calibrated["detail"]["frame_source"],
            serde_json::json!("inline")
        );
        assert!(
            calibrated["detail"]["roi_rects"]["hud.health"]["width"]
                .as_u64()
                .unwrap_or(0)
                > 0,
            "missing pixel roi_rects in evaluate-sensors output: {calibrated}"
        );
        assert!(
            calibrated["detail"]["roi_rects"]["hud.mana"]["width"]
                .as_u64()
                .unwrap_or(0)
                > 0,
            "missing hud.mana pixel roi_rect: {calibrated}"
        );
        assert!(
            calibrated["detail"]["detected_orbs"]["vital.health_ratio"]["radius"]
                .as_u64()
                .unwrap_or(0)
                > 0,
            "missing detected health orb: {calibrated}"
        );
        assert!(
            calibrated["detail"]["detected_orbs"]["vital.mana_ratio"]["radius"]
                .as_u64()
                .unwrap_or(0)
                > 0,
            "missing detected mana orb: {calibrated}"
        );
        assert!(
            crop_out.exists(),
            "expected bounded .bmp HUD crop at {}",
            crop_out.display()
        );
        assert_eq!(
            calibrated["unresolved_sensors"]["vital.energy_ratio"],
            serde_json::json!("missing-roi:fishing.energyOrb"),
            "{calibrated}"
        );
        assert!(
            calibrated["measured_sensors"].as_u64().unwrap() >= 2,
            "{calibrated}"
        );

        // Codex's verdict-helper probes (tagged SensorFactValue wire shape).
        let verdict = |readings: serde_json::Value| {
            let mut step = serde_json::json!({ "ok": true, "detail": { "readings": readings } });
            fail_step_on_missing_rois(&mut step);
            step
        };
        let unknown = |why: &str| serde_json::json!({ "kind": "unknown", "value": why });
        let all_unknown_mixed = verdict(serde_json::json!({
            "vital.health_ratio": unknown("roi out of bounds"),
            "vital.energy_ratio": unknown("missing-roi:fishing.energyOrb"),
        }));
        assert_eq!(all_unknown_mixed["ok"], false, "{all_unknown_mixed}");
        assert_eq!(
            all_unknown_mixed["unresolved_sensors"]["vital.health_ratio"],
            "roi out of bounds"
        );
        let unsupported_only = verdict(serde_json::json!({
            "x": unknown("unsupported-sensor-kind"),
        }));
        assert_eq!(unsupported_only["ok"], false, "{unsupported_only}");
        let empty_ocr_only = verdict(serde_json::json!({
            "hud.prompt_text": { "kind": "text", "value": "" },
            "vital.health_ratio": unknown("hud-absent-uniform-roi"),
        }));
        assert_eq!(empty_ocr_only["ok"], false, "{empty_ocr_only}");
        let mixed_valid = verdict(serde_json::json!({
            "vital.health_ratio": { "kind": "ratio", "value": 0.8 },
            "vital.energy_ratio": unknown("missing-roi:fishing.energyOrb"),
        }));
        assert_eq!(mixed_valid["ok"], true, "{mixed_valid}");
        assert_eq!(mixed_valid["measured_sensors"], 1);

        let uncalibrated = evaluate_frame(
            &mut host,
            serde_json::json!({ "command": "evaluate-sensors", "slug": "w101" }),
            &hud_frame,
        );
        assert_eq!(uncalibrated["ok"], false, "{uncalibrated}");
    }

    #[test]
    fn w101_shared_manifest_has_verified_build_pin_and_same_frame_sensor_request() {
        let games_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let w101_dir = games_dir.join("w101");
        let raw = std::fs::read_to_string(w101_dir.join("manifest.json")).expect("read manifest");
        let manifest =
            maelstrom_core::adapter_manifest::AdapterManifest::from_json(&raw).expect("parse");
        assert_eq!(
            manifest.game_build_fingerprint.as_deref(),
            Some("10cf58951f433528657fbbdf4f4b3a172e8dbd6c0b3e1d1f9c15364e1bab0ac4")
        );
        assert!(
            manifest.validate_live_qualification_ready().is_ok(),
            "shared w101 manifest must carry verified build pin"
        );

        let crop_p = Path::new("logs/hud_crop_w101.bmp");
        let req = sensor_qualification_request("w101", &w101_dir, Some(crop_p));
        assert_eq!(req["use_cached_frame"], serde_json::json!(true));
        assert_eq!(req["wait_ms"], serde_json::json!(0));
        assert!(req["hud_calib"].as_str().is_some());
        assert_eq!(
            req["export_hud_crop_path"],
            serde_json::json!("logs/hud_crop_w101.bmp")
        );
    }

    #[test]
    fn recording_env_pipe_import_publish_and_exactly_once_virtual_dispatch() {
        use maelstrom_core::recording_env::{
            ClockAlignment, FieldProvenance, LegalActionCandidate, NeutralRecordedObservation,
            ObservationBinding, RecordedAssetKind, RecordedAssetRef, RecordedFrameRecord,
            RecordingManifest, ReplayModalityMask, ReplayNamespace, ViewportMetadata,
        };
        use std::collections::BTreeMap;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 100).expect("open host");

        let ns = ReplayNamespace::new("pipe-rec-01").expect("ns");
        let binding = ObservationBinding {
            target_session_id: "pipe-rec-01".to_string(),
            target_window_id: "hwnd-42".to_string(),
            encounter_id: "enc-1".to_string(),
            actor_id: "wiz-1".to_string(),
            round: Some(1),
            revision: 1,
            card_instance_id: Some("card-1".to_string()),
        };
        let clock = ClockAlignment {
            source_clock_ms: 1000,
            virtual_time_ms: 1000,
            uncertainty_ms: 2,
            gap_ms: 0,
        };
        let obs = NeutralRecordedObservation {
            replay_namespace: ns,
            binding: binding.clone(),
            clock,
            modalities: ReplayModalityMask {
                pixels: false,
                ui_tree: false,
                telemetry: true,
            },
            in_combat: Some(true),
            entities: Vec::new(),
            party_vitals: Vec::new(),
            ordered_interrupts: Vec::new(),
            mitigation_expiries: Vec::new(),
            legal_action_candidates: vec![LegalActionCandidate {
                action_id: "strike:boss".to_string(),
                label: "Strike".to_string(),
                card_instance_id: Some("card-1".to_string()),
                target_actor_id: Some("boss".to_string()),
                legal: true,
                provenance: FieldProvenance::observed("telemetry", 0, 1.0),
            }],
            ui_tree_nodes: Vec::new(),
            events: Vec::new(),
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: BTreeMap::new(),
        };
        let digest = "c".repeat(64);
        let manifest = RecordingManifest {
            schema_version: 1,
            session_id: "pipe-rec-01".to_string(),
            target_window_id: "hwnd-42".to_string(),
            game_id: "wizard101".to_string(),
            viewport: ViewportMetadata {
                width: 1280,
                height: 720,
                dpi: 96,
                build_id: "w101-pipe".to_string(),
                schema_version: 1,
            },
            assets: vec![RecordedAssetRef {
                asset_id: "a0".to_string(),
                relative_path: "a0.json".to_string(),
                sha256: digest.clone(),
                kind: RecordedAssetKind::TelemetrySnapshot,
                byte_len: 10,
            }],
            frames: vec![RecordedFrameRecord {
                frame_id: "f0".to_string(),
                clock,
                binding,
                asset_ids: vec!["a0".to_string()],
                pixel_observation: None,
                ui_tree_observation: None,
                telemetry_observation: Some(obs),
                raw_unknown_fields: BTreeMap::new(),
                scorer_truth: None,
            }],
        };

        let import_req = serde_json::json!({
            "command": "recording-env-import",
            "manifest": manifest,
            "verified_hashes": { "a0": digest },
        });
        let import_resp: serde_json::Value =
            serde_json::from_str(&host.handle_command(&import_req.to_string(), 101))
                .expect("import resp");
        assert_eq!(import_resp["ok"], true, "{import_resp}");
        assert_eq!(import_resp["physical_dispatch_allowed"], false);
        assert_eq!(import_resp["hash_source"], "caller-supplied");

        // With recording_dir, the file's bytes decide: a caller digest echoing the manifest
        // cannot cover a mismatching file, and a missing file fails as MissingAsset.
        let rec_dir = tmp.path().join("rec");
        std::fs::create_dir_all(&rec_dir).expect("rec dir");
        std::fs::write(rec_dir.join("a0.json"), b"not the pinned bytes").expect("asset");
        let mut dir_req = import_req.clone();
        dir_req["recording_dir"] = serde_json::json!(rec_dir.to_string_lossy());
        let mismatch = host.handle_command(&dir_req.to_string(), 101);
        assert!(mismatch.contains("CorruptAssetHash"), "{mismatch}");
        std::fs::remove_file(rec_dir.join("a0.json")).expect("remove asset");
        let missing = host.handle_command(&dir_req.to_string(), 101);
        assert!(missing.contains("MissingAsset"), "{missing}");
        // An asset path that leaves the recording directory is never read and fails import,
        // even when the caller supplies the matching digest.
        let mut escape_req = dir_req.clone();
        escape_req["manifest"]["assets"][0]["relative_path"] = serde_json::json!("../a0.json");
        let escape = host.handle_command(&escape_req.to_string(), 101);
        assert!(escape.contains("unsafe relative_path"), "{escape}");
        // Re-import the caller-supplied manifest so the rest of the test runs on it.
        assert!(host
            .handle_command(&import_req.to_string(), 101)
            .contains(r#""ok":true"#));

        let pub_req = serde_json::json!({
            "command": "recording-env-publish",
            "decision_time_ms": 1000,
            "mode": "telemetry_only",
        });
        let pub_resp: serde_json::Value =
            serde_json::from_str(&host.handle_command(&pub_req.to_string(), 102))
                .expect("publish resp");
        assert_eq!(pub_resp["ok"], true, "{pub_resp}");
        assert_eq!(pub_resp["may_dispatch"], false);
        assert_eq!(pub_resp["replay_namespace"], "replay::pipe-rec-01");

        let disp_req = serde_json::json!({
            "command": "recording-env-dispatch",
            "decision_time_ms": 1000,
            "action_id": "strike:boss",
            "target_actor_id": "boss",
        });
        let disp_1: serde_json::Value =
            serde_json::from_str(&host.handle_command(&disp_req.to_string(), 103)).expect("disp 1");
        assert_eq!(disp_1["ok"], true, "{disp_1}");
        assert_eq!(disp_1["receipt"]["physical_input_dispatched"], false);

        // Duplicate dispatch at the same decision_time_ms & revision must fail closed.
        let disp_2: serde_json::Value =
            serde_json::from_str(&host.handle_command(&disp_req.to_string(), 104)).expect("disp 2");
        assert_eq!(disp_2["ok"], false, "{disp_2}");
    }

    #[test]
    fn pipe_name_for_root_matches_dotnet_job_deck_wire_across_slashes_and_nonexistent_paths() {
        let a = pipe_name_for_root(Path::new(r"C:\MaelstromNonExistentTest\sub\..\data\"));
        let b = pipe_name_for_root(Path::new("c:/maelstromnonexistenttest/data"));
        let c = pipe_name_for_root(Path::new(r"C:\MaelstromNonExistentTest\data"));
        assert_eq!(a, b);
        assert_eq!(b, c);
        assert_eq!(canonicalize_pipe_root_key(Path::new(r"C:\")), r"C:\");
    }

    /// .NET `GetFullPath` neither resolves links nor folds case beyond a 1:1 map, so the pipe
    /// key must not either (grounding 5b1afeb2).
    #[test]
    fn pipe_root_key_keeps_links_unresolved_and_uppercases_like_dotnet() {
        assert_eq!(
            canonicalize_pipe_root_key(Path::new(r"C:\Maelstrom\café")),
            r"C:\MAELSTROM\CAFÉ"
        );
        assert_eq!(
            canonicalize_pipe_root_key(Path::new(r"C:\Maelstrom\straße")),
            r"C:\MAELSTROM\STRAßE"
        );

        #[cfg(windows)]
        {
            let tmp = tempfile::tempdir().expect("tempdir");
            let target = tmp.path().join("target");
            std::fs::create_dir_all(&target).expect("target dir");
            let link = tmp.path().join("link");
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .is_ok_and(|o| o.status.success());
            // Directory junctions need no elevation, so a failure here is a real test failure.
            assert!(made, "mklink /J failed");
            let key = canonicalize_pipe_root_key(&link);
            assert!(key.ends_with(r"\LINK"), "{key}");
            assert_ne!(pipe_name_for_root(&link), pipe_name_for_root(&target));
        }
    }

    #[test]
    fn diagnose_pipe_endpoint_detects_missing_and_active_named_pipe_listener() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let before = diagnose_pipe_endpoint(tmp.path());
        assert!(!before.expected_pipe_listening);

        #[cfg(windows)]
        {
            let pipe = before.expected_pipe_name.clone();
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
            let server_pipe = pipe.clone();
            let handle = std::thread::spawn(move || {
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |_| {
                    r#"{"ok":true,"pong":true}"#.to_string()
                })
            });
            ready_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("ready");

            let mut detected = false;
            for _ in 0..50 {
                let diag = diagnose_pipe_endpoint(tmp.path());
                if diag.expected_pipe_listening {
                    detected = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            // Send one ping so the single-request server exits cleanly.
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&pipe)
            {
                let _ = write_frame(&mut f, br#"{"command":"ping"}"#);
                let _ = read_frame(&mut f);
            }
            let _ = handle.join();
            assert!(detected, "expected active listener to be discovered");
        }
    }

    #[test]
    fn transactional_workspace_knowledge_reload_preserves_state_and_subscribers_on_failure() {
        use maelstrom_core::data_service::{DataTopic, DataTopicMask};

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates dir")
            .parent()
            .expect("repo root");
        let games_dir = repo_root.join("games");
        let w101_dir = games_dir.join("w101");

        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(games_dir.clone()), None, 1000).expect("host");
        let kn_rx = host.subscribe_data_topics(DataTopicMask::from_topic(DataTopic::Knowledge));
        let _ = kn_rx.try_recv().expect("initial knowledge snapshot");

        // 1. Valid load commits revision 1 and notifies the existing subscriber once.
        let ok1: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "w101",
                    "workspace_dir": w101_dir.to_string_lossy(),
                })
                .to_string(),
                1001,
            ),
        )
        .expect("json");
        assert_eq!(ok1["ok"], true, "{ok1}");
        assert_eq!(ok1["tables_loaded"], 7, "{ok1}");
        assert_eq!(ok1["revision"], 1, "{ok1}");
        let sub_snap1 = kn_rx.try_recv().expect("subscriber rev 1");
        assert_eq!(sub_snap1.knowledge.as_ref().expect("kn").revision, 1);
        assert!(
            kn_rx.try_recv().is_err(),
            "expected exactly one notification"
        );

        // 2. Nonexistent workspace must fail closed and preserve revision 1 + subscriber.
        let missing_dir = tmp.path().join("no-such-workspace");
        let fail_missing: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "ghost",
                    "workspace_dir": missing_dir.to_string_lossy(),
                })
                .to_string(),
                1002,
            ),
        )
        .expect("json");
        assert_eq!(fail_missing["ok"], false, "{fail_missing}");
        assert!(kn_rx.try_recv().is_err(), "failed reload must not notify");

        let summary_after_missing: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
            1003,
        ))
        .expect("summary");
        assert_eq!(summary_after_missing["tables_loaded"], 7);
        assert_eq!(summary_after_missing["revision"], 1);
        assert_eq!(summary_after_missing["anchor_count"], ok1["anchor_count"]);

        // 3. Corrupt JSON workspace must also fail closed and preserve revision 1 + subscriber.
        let bad_dir = tmp.path().join("corrupt-ws");
        std::fs::create_dir_all(&bad_dir).expect("mkdir");
        std::fs::write(bad_dir.join("world_topology.json"), "{ not valid json").expect("write");
        let fail_corrupt: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "corrupt",
                    "workspace_dir": bad_dir.to_string_lossy(),
                })
                .to_string(),
                1004,
            ),
        )
        .expect("json");
        assert_eq!(fail_corrupt["ok"], false, "{fail_corrupt}");
        assert!(kn_rx.try_recv().is_err(), "corrupt reload must not notify");

        // 4. Subsequent valid reload must reach the SAME surviving subscriber once at revision 2.
        let ok2: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "w101",
                    "workspace_dir": w101_dir.to_string_lossy(),
                })
                .to_string(),
                1005,
            ),
        )
        .expect("json");
        assert_eq!(ok2["ok"], true, "{ok2}");
        assert_eq!(ok2["revision"], 2, "{ok2}");
        let sub_snap2 = kn_rx.try_recv().expect("surviving subscriber rev 2");
        assert_eq!(sub_snap2.knowledge.as_ref().expect("kn").revision, 2);
        assert!(
            kn_rx.try_recv().is_err(),
            "expected exactly one notification"
        );
    }

    #[test]
    fn evaluate_sensors_publishes_to_data_subscribers_and_marks_empty_ocr_unknown() {
        use maelstrom_core::data_service::{DataTopic, DataTopicMask};

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 2000).expect("host");
        let ctx_rx = host.subscribe_data_topics(DataTopicMask::from_topic(DataTopic::Context));
        let res_rx = host.subscribe_data_topics(DataTopicMask::from_topic(DataTopic::Resources));
        let _ = ctx_rx.try_recv().expect("initial ctx");
        let _ = res_rx.try_recv().expect("initial res");

        let manifest_json = r#"{
            "schema_version": 1,
            "game_id": "sensor-pub-test",
            "pack_revision": "0.1.0",
            "provides_data": {
                "ui.prompt_text": { "kind": "ocr_region", "roi_key": "hud.prompt" },
                "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.health", "orientation": "horizontal" },
                "vital.mana_ratio": { "kind": "bar_gauge", "roi_key": "hud.mana", "orientation": "horizontal" }
            }
        }"#;

        // 32x16 frame: top half solid white (blank OCR), bottom half bright red bar (100% active).
        let (w, h) = (32u32, 16u32);
        let mut bgra = vec![255u8; (w * h * 4) as usize];
        for y in 8..16usize {
            for x in 0..32usize {
                let i = (y * (w as usize) + x) * 4;
                bgra[i] = 10;
                bgra[i + 1] = 10;
                bgra[i + 2] = 240;
                bgra[i + 3] = 255;
            }
        }
        let resp: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "evaluate-sensors",
                    "slug": "sensor-pub-test",
                    "manifest_json": manifest_json,
                    "width": w,
                    "height": h,
                    "bgra": bgra,
                    "rois": {
                        "hud.prompt": { "x": 0, "y": 0, "width": 32, "height": 8 },
                        "hud.health": { "x": 0, "y": 8, "width": 32, "height": 8 },
                        "hud.mana": { "x": 0, "y": 8, "width": 32, "height": 8 }
                    }
                })
                .to_string(),
                0,
            ),
        )
        .expect("eval json");

        assert_eq!(resp["ok"], true, "{resp}");
        assert_eq!(
            resp["readings"]["ui.prompt_text"]["kind"], "unknown",
            "{resp}"
        );
        assert_eq!(
            resp["readings"]["vital.health_ratio"]["kind"], "ratio",
            "{resp}"
        );
        assert!(resp["ingestion_receipt"]["identity"]["observation_id"].is_string());

        let delivered_ctx = ctx_rx
            .try_recv()
            .expect("context subscriber received sensor update");
        let readback = delivered_ctx
            .build_subscriber_readback("coach-sub")
            .expect("readback");
        assert_eq!(
            readback.identity.observation_id,
            resp["ingestion_receipt"]["identity"]["observation_id"]
                .as_str()
                .expect("obs id")
        );
        assert!(readback.observed_booleans.all_unknown());

        let delivered_res = res_rx
            .try_recv()
            .expect("resources subscriber received vital ratio");
        let res = delivered_res.resources.expect("resources domain");
        assert!((res.health_ratio - 1.0).abs() < 0.01);
        // Caller-supplied pixels are not attributed to a game window.
        assert!(readback.identity.target_hwnd.is_none() && readback.identity.target_pid.is_none());

        // A second pipe request (`now_ms == 0`) publishes too; with tri-state
        // `ObservedResourceVitals`, a partial measurement publishes `health = Some(1.0)` and
        // `mana = None` (unknown) rather than retaining stale mana, and evaluating sensors
        // executes no steps.
        host.connected_hwnd = Some(42);
        let again: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "evaluate-sensors",
                    "slug": "sensor-pub-test",
                    "manifest_json": manifest_json,
                    "width": w,
                    "height": h,
                    "bgra": bgra,
                    "rois": { "hud.health": { "x": 0, "y": 8, "width": 32, "height": 8 } }
                })
                .to_string(),
                0,
            ),
        )
        .expect("eval json");
        assert!(again["ingestion_error"].is_null(), "{again}");
        assert!(again["ingestion_receipt"]["identity"]["target_hwnd"].is_null());
        let partial_res = res_rx
            .try_recv()
            .expect("resources subscriber receives tri-state vitals")
            .resources
            .expect("resources domain");
        assert!(partial_res
            .observed_vitals
            .health_ratio
            .is_some_and(|v| (v - 1.0).abs() < 0.01));
        assert_eq!(partial_res.observed_vitals.mana_ratio, None);
        assert_eq!(host.step_counter, 0);

        // When the HUD disappears (no vital ROIs resolve), observed_vitals clears to all-None.
        let hud_gone: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "evaluate-sensors",
                    "slug": "sensor-pub-test",
                    "manifest_json": manifest_json,
                    "width": w,
                    "height": h,
                    "bgra": vec![255u8; (w * h * 4) as usize],
                    "rois": { "hud.prompt": { "x": 0, "y": 0, "width": 32, "height": 8 } }
                })
                .to_string(),
                0,
            ),
        )
        .expect("hud gone json");
        assert_eq!(hud_gone["ok"], true, "{hud_gone}");
        let mut latest_res = None;
        while let Ok(s) = res_rx.try_recv() {
            latest_res = s.resources;
        }
        assert!(latest_res
            .expect("cleared resources update")
            .observed_vitals
            .all_unknown());

        // A quest objective alone never becomes the active UI prompt.
        let mut readings = std::collections::BTreeMap::new();
        readings.insert(
            "quest.objective".to_string(),
            crate::adapter_sensors::SensorFactValue::Text("Find Lantern".to_string()),
        );
        host.publish_sensor_readings_to_data_server("w101", "inline", None, 0, &readings)
            .expect("publish");
        assert_eq!(
            host.data_server.categorized.context().active_ui_prompt,
            None
        );

        // A refused publication is reported, not hidden.
        host.publish_sensor_readings_to_data_server("w101", "wgc-cached", Some(1), 500, &readings)
            .expect("first capture");
        assert!(host
            .publish_sensor_readings_to_data_server("w101", "wgc-cached", Some(1), 500, &readings)
            .is_err());

        // Captured-window vitals carry target identity and cannot be overwritten or cleared by
        // caller-supplied inline pixels (`frame_seq == None`).
        let mut live_vitals = std::collections::BTreeMap::new();
        live_vitals.insert(
            "vital.health_ratio".to_string(),
            crate::adapter_sensors::SensorFactValue::Ratio(0.84),
        );
        live_vitals.insert(
            "vital.mana_ratio".to_string(),
            crate::adapter_sensors::SensorFactValue::Ratio(0.62),
        );
        host.publish_sensor_readings_to_data_server(
            "w101",
            "wgc-cached",
            Some(2),
            1_000,
            &live_vitals,
        )
        .expect("captured vitals");
        let after_live = host.data_server.categorized.resources().clone();
        assert_eq!(after_live.observed_vitals.health_ratio, Some(0.84));
        assert_eq!(after_live.observed_vitals.mana_ratio, Some(0.62));
        assert_eq!(
            after_live
                .observation_identity
                .as_ref()
                .and_then(|id| id.target_hwnd),
            Some(42)
        );

        let mut inline_empty = std::collections::BTreeMap::new();
        inline_empty.insert(
            "vital.health_ratio".to_string(),
            crate::adapter_sensors::SensorFactValue::Unknown("hud absent".to_string()),
        );
        inline_empty.insert(
            "vital.mana_ratio".to_string(),
            crate::adapter_sensors::SensorFactValue::Unknown("hud absent".to_string()),
        );
        host.publish_sensor_readings_to_data_server("w101", "inline", None, 0, &inline_empty)
            .expect("inline eval");
        // Resident captured-window vitals remain intact!
        assert_eq!(
            host.data_server
                .categorized
                .resources()
                .observed_vitals
                .health_ratio,
            Some(0.84)
        );
        assert_eq!(
            host.data_server
                .categorized
                .resources()
                .observed_vitals
                .mana_ratio,
            Some(0.62)
        );

        // A newer captured frame with HUD absent DOES clear observed_vitals to unknown.
        host.publish_sensor_readings_to_data_server(
            "w101",
            "wgc-cached",
            Some(3),
            1_500,
            &inline_empty,
        )
        .expect("captured hud gone");
        assert!(host
            .data_server
            .categorized
            .resources()
            .observed_vitals
            .all_unknown());
    }

    #[test]
    fn pipe_ingest_adapter_snapshot_and_subscriber_readback_round_trip() {
        use maelstrom_core::data_service::{AdapterInternalSnapshot, DataTopic, DataTopicMask};

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 3000).expect("host");
        let ctx_rx = host.subscribe_data_topics(DataTopicMask::from_topic(DataTopic::Context));
        let _ = ctx_rx.try_recv().expect("initial ctx");

        let absent = AdapterInternalSnapshot::absent_provider(
            "pipe-absent-001",
            "wizard101",
            "uia-raw-view",
            Some(59852),
            Some(1_888_684_710),
            1_764_731_000_000,
        );
        let ingest_resp: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-ingest-adapter-snapshot",
                    "snapshot": absent,
                })
                .to_string(),
                3001,
            ),
        )
        .expect("ingest json");
        assert_eq!(ingest_resp["ok"], true, "{ingest_resp}");
        assert_eq!(
            ingest_resp["receipt"]["identity"]["provider_present"],
            false
        );
        assert_eq!(ingest_resp["receipt"]["subscribers_notified"], 1);

        let readback_resp: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-subscriber-readback",
                    "subscriber_id": "pipe-qual-sub",
                })
                .to_string(),
                3002,
            ),
        )
        .expect("readback json");
        assert_eq!(readback_resp["ok"], true, "{readback_resp}");
        assert_eq!(
            readback_resp["readback"]["identity"],
            ingest_resp["receipt"]["identity"]
        );
        assert!(readback_resp["readback"]["observed_booleans"]["in_combat"].is_null());

        let delivered = ctx_rx.try_recv().expect("in-process subscriber delivery");
        let sub_rb = delivered
            .build_subscriber_readback("inproc-sub")
            .expect("inproc readback");
        assert_eq!(sub_rb.identity.observation_id, "pipe-absent-001");
        assert!(sub_rb.observed_booleans.all_unknown());
    }

    #[test]
    fn client_build_status_pipe_command_classifies_tiers_and_fails_closed() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 4000).expect("host");

        // Missing required arguments fail closed.
        let bad: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "client-build-status" }).to_string(),
            4001,
        ))
        .expect("json");
        assert_eq!(bad["ok"], false);

        // Synthetic install with minimal valid PE executable -> Tier 0 when hash matches, Tier 2 when hash differs & sig missing.
        let install = tmp.path().join("w101-install");
        std::fs::create_dir_all(install.join("Bin")).expect("mkdir Bin");
        let mut pe = vec![0u8; 0x58 + 40 + 64];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        let tbl = 0x58;
        pe[tbl..tbl + 5].copy_from_slice(b".text");
        pe[tbl + 8..tbl + 12].copy_from_slice(&64u32.to_le_bytes());
        pe[tbl + 12..tbl + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[tbl + 16..tbl + 20].copy_from_slice(&64u32.to_le_bytes());
        pe[tbl + 20..tbl + 24].copy_from_slice(&((tbl + 40) as u32).to_le_bytes());
        pe[tbl + 36..tbl + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        std::fs::write(install.join("Bin").join("WizardGraphicalClient.exe"), &pe).expect("write");
        std::fs::create_dir_all(install.join("Data").join("GameData")).expect("mkdir GameData");
        std::fs::write(install.join("Data").join("GameData").join("Root.wad"), b"w").expect("wad");
        let sha = maelstrom_core::virtual_patch::sha256_hex(&pe);

        let t0: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "client-build-status",
                    "install_root": install.to_string_lossy(),
                    "reviewed_exe_sha256": sha,
                })
                .to_string(),
                4002,
            ),
        )
        .expect("t0 json");
        assert_eq!(t0["ok"], true, "{t0}");
        assert_eq!(t0["classification"]["tier"], "tier0_asset_or_unchanged");
        // Archives are counted, never listed: 2694 of them overflow MAX_FRAME_BYTES.
        assert_eq!(t0["classification"]["wad_count"], 1);
        assert!(!t0.to_string().contains("Root.wad"), "{t0}");

        let t2: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "client-build-status",
                    "install_root": install.to_string_lossy(),
                    "reviewed_exe_sha256": "0000000000000000",
                })
                .to_string(),
                4003,
            ),
        )
        .expect("t2 json");
        assert_eq!(t2["ok"], true, "{t2}");
        assert_eq!(
            t2["classification"]["tier"],
            "tier2_signature_or_layout_drift"
        );

        let mut ask = |command: &str, replace: bool| -> serde_json::Value {
            let request = serde_json::json!({
                "command": command,
                "install_root": install.to_string_lossy(),
                "reviewed_exe_sha256": sha,
                "replace": replace,
            });
            serde_json::from_str(&host.handle_command(&request.to_string(), 4004)).expect("json")
        };
        assert_eq!(
            ask("client-build-status", false)["classification"]["baseline_checked"],
            false
        );
        let captured = ask("client-build-capture-baseline", false);
        assert_eq!(captured["ok"], true, "{captured}");
        assert_eq!(ask("client-build-capture-baseline", false)["ok"], false);
        std::fs::write(
            install.join("Data").join("GameData").join("Root.wad"),
            b"patched",
        )
        .expect("patch");
        let drifted = ask("client-build-status", false);
        assert_eq!(
            drifted["classification"]["wad_change_count"], 1,
            "{drifted}"
        );
        assert_eq!(
            drifted["classification"]["wad_changes"][0],
            "changed:Root.wad"
        );
        // S1 drift ledger recorded all status checks under data_root without touching the install.
        assert!(drifted["drift_ledger_episode_id"].is_string(), "{drifted}");
        assert!(drifted["drift_ledger_error"].is_null(), "{drifted}");
        let ledger_path = crate::client_build::drift_ledger_path(tmp.path());
        assert!(ledger_path.is_file(), "drift ledger sqlite should exist");
        let ledger =
            crate::replay_index::ReplayIndexStore::open(&ledger_path).expect("open drift ledger");
        let rows = ledger
            .query_by_workspace_and_hypothesis("w101", None)
            .expect("query drift ledger");
        assert!(
            rows.len() >= 3,
            "expected Tier 0, Tier 2, and asset-drift ledger entries, got {}",
            rows.len()
        );
        assert!(
            rows.iter().any(|r| {
                r.ach_hypothesis
                    .as_deref()
                    .is_some_and(|h| h.contains("tier=tier2_signature_or_layout_drift"))
            }),
            "missing tier2 entry in drift ledger"
        );
        assert!(
            rows.iter().any(|r| {
                r.ach_hypothesis
                    .as_deref()
                    .is_some_and(|h| h.contains("wad_changes=1"))
            }),
            "missing asset-drift entry in drift ledger"
        );
    }

    #[test]
    fn adapter_select_syncs_and_clears_stale_knowledge_across_workspaces_transactionally() {
        use maelstrom_core::data_service::{DataTopic, DataTopicMask};

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let games_copy = tmp.path().join("games");
        for slug in ["w101", "dodge"] {
            let src = repo_games.join(slug);
            let dst = games_copy.join(slug);
            std::fs::create_dir_all(&dst).expect("mkdir slug");
            for entry in std::fs::read_dir(&src).expect("readdir") {
                let entry = entry.expect("entry");
                if entry.path().is_file() {
                    std::fs::copy(entry.path(), dst.join(entry.file_name())).expect("copy");
                }
            }
        }
        // Add a third workspace whose manifest is valid but whose knowledge table JSON is corrupt.
        let corrupt_dir = games_copy.join("corruptpack");
        std::fs::create_dir_all(&corrupt_dir).expect("mkdir corrupt");
        std::fs::write(
            corrupt_dir.join("manifest.json"),
            r#"{"schema_version":1,"game_id":"corruptpack","pack_revision":"0.1.0"}"#,
        )
        .expect("write corrupt manifest");
        std::fs::write(corrupt_dir.join("world_topology.json"), "{ invalid json")
            .expect("write corrupt topo");

        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(games_copy.clone()), None, 5000).expect("host");
        let kn_rx = host.subscribe_data_topics(DataTopicMask::from_topic(DataTopic::Knowledge));
        let _ = kn_rx.try_recv().expect("initial knowledge");

        // 1. Selecting w101 loads all 7 knowledge tables and notifies subscriber once.
        let sel_w101: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "w101" }).to_string(),
            5001,
        ))
        .expect("sel w101");
        assert_eq!(sel_w101["ok"], true, "{sel_w101}");
        let sum_w101: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
            5002,
        ))
        .expect("sum w101");
        assert_eq!(sum_w101["tables_loaded"], 7, "{sum_w101}");
        let _ = kn_rx.try_recv().expect("w101 knowledge notification");
        assert!(kn_rx.try_recv().is_err());

        // 2. Selecting a pack with corrupt knowledge JSON fails closed without changing selection
        //    or wiping W101's loaded knowledge tables.
        let sel_corrupt: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "corruptpack" }).to_string(),
            5003,
        ))
        .expect("sel corrupt");
        assert_eq!(sel_corrupt["ok"], false, "{sel_corrupt}");
        assert_eq!(host.selected_workspace.as_deref(), Some("w101"));
        assert!(kn_rx.try_recv().is_err(), "failed select must not notify");
        let sum_after_fail: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
            5004,
        ))
        .expect("sum after fail");
        assert_eq!(sum_after_fail["tables_loaded"], 7, "{sum_after_fail}");

        // 3. Selecting dodge (valid workspace with 0 tables) clears stale W101 knowledge tables.
        let sel_dodge: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "dodge" }).to_string(),
            5005,
        ))
        .expect("sel dodge");
        assert_eq!(sel_dodge["ok"], true, "{sel_dodge}");
        let sum_dodge: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
            5006,
        ))
        .expect("sum dodge");
        assert_eq!(sum_dodge["tables_loaded"], 0, "{sum_dodge}");
        assert_eq!(sum_dodge["anchor_count"], 0, "{sum_dodge}");
        assert_eq!(sum_dodge["game_id"], "dodge", "{sum_dodge}");
        let cleared_snap = kn_rx
            .try_recv()
            .expect("dodge knowledge clear notification")
            .knowledge
            .expect("knowledge");
        assert_eq!(cleared_snap.game_id, "dodge");
        assert!(cleared_snap.world_topology_json.is_none());

        // 4. Re-selecting w101 restores its 7 knowledge tables cleanly.
        let sel_w101_again: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "w101" }).to_string(),
            5007,
        ))
        .expect("sel w101 again");
        assert_eq!(sel_w101_again["ok"], true, "{sel_w101_again}");
        let sum_restored: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
            5008,
        ))
        .expect("sum restored");
        assert_eq!(sum_restored["tables_loaded"], 7, "{sum_restored}");
    }

    #[test]
    fn w101_detect_quest_arrow_pipe_command_handles_file_input_and_fail_closed_negatives() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 6000).expect("host");

        // Missing bgra / bgra_path fails closed.
        let missing: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "w101-detect-quest-arrow", "width": 1280, "height": 720 }).to_string(),
            6001,
        ))
        .expect("missing");
        assert_eq!(missing["ok"], false);

        // Blank non-yellow BGRA frame on disk -> detected: false, ok: false.
        let raw_path = tmp.path().join("blank_1280x720.bgra");
        std::fs::write(&raw_path, vec![20u8; 1280 * 720 * 4]).expect("write blank");
        let blank: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "w101-detect-quest-arrow",
                    "width": 1280,
                    "height": 720,
                    "bgra_path": raw_path.to_string_lossy(),
                    "observed_ms": 6002,
                })
                .to_string(),
                6002,
            ),
        )
        .expect("blank");
        assert_eq!(blank["ok"], false, "{blank}");
        assert_eq!(blank["detected"], false, "{blank}");
        assert_eq!(blank["reason"], "NoValidArrowContour");
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn w101_quest_intent_and_fetch_planner_pipe_commands_work_offline_without_dispatch() {
        use maelstrom_w101::fetch_quest_planner::{
            FetchQuestObservation, FetchQuestPermission, FetchQuestPlannerConfig,
        };
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 7000).expect("host");

        // 1. Parse valid objective -> resolves Merle Ambrose anchor.
        let parsed_ok: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "w101-parse-quest-intent",
                    "objective_text": "Talk To Merle Ambrose in The Commons",
                })
                .to_string(),
                7001,
            ),
        )
        .expect("parse ok");
        assert_eq!(parsed_ok["ok"], true, "{parsed_ok}");
        assert_eq!(parsed_ok["execution_key"], "interact");
        assert!(parsed_ok["resolved_anchor"].is_object());

        // 2. Parse unknown verb -> ok: false fail-closed.
        let parsed_bad: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "w101-parse-quest-intent",
                    "objective_text": "Teleport to Malistaire in Dragonspyre",
                })
                .to_string(),
                7002,
            ),
        )
        .expect("parse bad");
        assert_eq!(parsed_bad["ok"], false, "{parsed_bad}");

        // 3. Fetch planner step in Observe mode emits zero physical dispatch.
        let cfg = FetchQuestPlannerConfig::observe_pinned(
            "12fe6958",
            59852,
            1_888_684_710,
            "pipe-fetch-01",
            VerifiedQuestAllowlist::mainline_and_titles(["The Lore of Magic"]),
        );
        assert_eq!(cfg.permission, FetchQuestPermission::Observe);
        let obs = FetchQuestObservation {
            now_ms: 7_003,
            build_hash: "12fe6958".to_string(),
            target_pid: Some(59852),
            target_hwnd: Some(1_888_684_710),
            window_focused: true,
            user_takeover_active: false,
            loading: Some(false),
            in_combat: Some(false),
            health_ratio: Some(0.95),
            mana_ratio: Some(0.90),
            quest_title: Some("The Lore of Magic".to_string()),
            quest_id: None,
            stage_id: None,
            is_mainline: Some(true),
            objective_text: Some("Talk To Merle Ambrose in The Commons".to_string()),
            objective_observed_ms: 6_950,
            quest_completed: false,
            fresh_arrow_screen_rad: None,
            arrived_at_target: false,
            interaction_prompt: None,
            dialogue_open: false,
            dialogue_text: None,
            dialogue_is_final: false,
            reward_screen_visible: false,
            offered_initial_objective: None,
        };
        let planned: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "w101-fetch-quest-plan-step",
                    "config": cfg,
                    "observation": obs,
                })
                .to_string(),
                7003,
            ),
        )
        .expect("plan step");
        assert_eq!(planned["ok"], true, "{planned}");
        assert_eq!(planned["physical_input_dispatched"], false);
        assert!(planned["decision"]["ObserveOnly"].is_object(), "{planned}");
    }

    #[test]
    fn knowledge_import_enforces_pack_identity_preserves_state_on_mismatch_and_allows_relocated_valid_pack(
    ) {
        use maelstrom_core::data_service::{DataTopic, DataTopicMask};

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let w101_dir = repo_games.join("w101");

        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games.clone()), None, 8000).expect("host");
        let kn_rx = host.subscribe_data_topics(DataTopicMask::from_topic(DataTopic::Knowledge));
        let _ = kn_rx.try_recv().expect("initial knowledge");

        // 1. Select w101 -> loads 7 tables.
        let sel_w101: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "w101" }).to_string(),
            8001,
        ))
        .expect("sel w101");
        assert_eq!(sel_w101["ok"], true, "{sel_w101}");
        let _ = kn_rx.try_recv().expect("w101 notification");

        // 2. Switch to dodge -> clears W101 tables; then attempt to spoof w101 dir under dodge OR w101.
        for other_slug in ["dodge", "minecraft"] {
            let sel_other: serde_json::Value = serde_json::from_str(&host.handle_command(
                &serde_json::json!({ "command": "adapter-select", "slug": other_slug }).to_string(),
                8002,
            ))
            .expect("sel other");
            assert_eq!(sel_other["ok"], true, "{sel_other}");
            let _ = kn_rx.try_recv().expect("clear notification");
            let before_summary: serde_json::Value = serde_json::from_str(&host.handle_command(
                &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
                8003,
            ))
            .expect("before summary");
            assert_eq!(before_summary["tables_loaded"], 0, "{before_summary}");
            assert_eq!(before_summary["anchor_count"], 0, "{before_summary}");
            let before_rev = before_summary["revision"].as_u64().expect("rev");

            // Spoof attempt A: pass selected game_id (`dodge`/`minecraft`) with `games/w101` path.
            let spoof_a: serde_json::Value = serde_json::from_str(
                &host.handle_command(
                    &serde_json::json!({
                        "command": "data-load-workspace-knowledge",
                        "game_id": other_slug,
                        "workspace_dir": w101_dir.to_string_lossy(),
                    })
                    .to_string(),
                    8004,
                ),
            )
            .expect("spoof a");
            assert_eq!(spoof_a["ok"], false, "{spoof_a}");
            assert!(
                spoof_a["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("source pack identity mismatch")),
                "{spoof_a}"
            );

            // Spoof attempt B: pass `game_id: "w101"` while `dodge`/`minecraft` is selected.
            let spoof_b: serde_json::Value = serde_json::from_str(
                &host.handle_command(
                    &serde_json::json!({
                        "command": "data-load-workspace-knowledge",
                        "game_id": "w101",
                        "workspace_dir": w101_dir.to_string_lossy(),
                    })
                    .to_string(),
                    8005,
                ),
            )
            .expect("spoof b");
            assert_eq!(spoof_b["ok"], false, "{spoof_b}");
            assert!(
                spoof_b["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("destination adapter identity mismatch")),
                "{spoof_b}"
            );

            // Neither rejected import mutated revision, tables, anchors, or notified subscribers.
            assert!(
                kn_rx.try_recv().is_err(),
                "mismatched import must not notify subscribers"
            );
            let after_summary: serde_json::Value = serde_json::from_str(&host.handle_command(
                &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
                8006,
            ))
            .expect("after summary");
            assert_eq!(after_summary["revision"].as_u64(), Some(before_rev));
            assert_eq!(after_summary["tables_loaded"], 0);
            assert_eq!(after_summary["anchor_count"], 0);
            assert_eq!(after_summary["game_id"], other_slug);
        }

        // 3. Relocated valid pack copy (arbitrary directory name with intact w101 manifest)
        //    succeeds when w101 is selected, while a manifest-less copy fails closed.
        let relocated = tmp.path().join("relocated-pack-copy");
        std::fs::create_dir_all(&relocated).expect("mkdir relocated");
        for entry in std::fs::read_dir(&w101_dir).expect("readdir w101") {
            let entry = entry.expect("entry");
            if entry.path().is_file() {
                std::fs::copy(entry.path(), relocated.join(entry.file_name())).expect("copy");
            }
        }
        let sel_w101_again: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "w101" }).to_string(),
            8007,
        ))
        .expect("sel w101 again");
        assert_eq!(sel_w101_again["ok"], true);
        let _ = kn_rx.try_recv().expect("w101 notification");

        let reloc_ok: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "w101",
                    "workspace_dir": relocated.to_string_lossy(),
                })
                .to_string(),
                8008,
            ),
        )
        .expect("reloc ok");
        assert_eq!(reloc_ok["ok"], true, "{reloc_ok}");
        assert_eq!(reloc_ok["tables_loaded"], 7, "{reloc_ok}");
        let rev_after_reloc = reloc_ok["revision"].as_u64().expect("rev");
        let _ = kn_rx.try_recv().expect("relocated notification");

        // Removing manifest.json from the relocated copy fails closed and preserves state.
        std::fs::remove_file(relocated.join("manifest.json")).expect("rm manifest");
        let no_manifest: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "w101",
                    "workspace_dir": relocated.to_string_lossy(),
                })
                .to_string(),
                8009,
            ),
        )
        .expect("no manifest");
        assert_eq!(no_manifest["ok"], false, "{no_manifest}");
        assert!(kn_rx.try_recv().is_err());
        let final_sum: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "data-knowledge-summary" }).to_string(),
            8010,
        ))
        .expect("final sum");
        assert_eq!(final_sum["revision"].as_u64(), Some(rev_after_reloc));
        assert_eq!(final_sum["tables_loaded"], 7);
    }

    #[test]
    fn pipe_data_subscribe_and_poll_proves_real_notification_counts_across_valid_and_rejected_switches(
    ) {
        use maelstrom_core::data_service::DataTopic;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let w101_dir = repo_games.join("w101");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games.clone()), None, 9000).expect("host");

        // 1. Register a real pipe Knowledge subscriber.
        let sub: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-subscribe",
                    "subscriber_id": "kn-qual",
                    "topic_mask": DataTopic::Knowledge as u32,
                })
                .to_string(),
                9001,
            ),
        )
        .expect("subscribe");
        assert_eq!(sub["ok"], true, "{sub}");

        // 2. Valid w101 select notifies subscriber once and delivers 7 tables.
        let sel_w101: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "w101" }).to_string(),
            9002,
        ))
        .expect("sel w101");
        assert_eq!(sel_w101["ok"], true, "{sel_w101}");
        assert_eq!(
            sel_w101["knowledge"]["subscribers_notified"], 1,
            "{sel_w101}"
        );

        let poll1: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-poll-subscriber",
                    "subscriber_id": "kn-qual",
                })
                .to_string(),
                9003,
            ),
        )
        .expect("poll1");
        assert_eq!(poll1["delivered_count"], 1, "{poll1}");
        assert_eq!(poll1["notifications"][0]["knowledge"]["game_id"], "w101");
        assert_eq!(poll1["notifications"][0]["knowledge"]["tables_loaded"], 7);

        // 3. Valid switch to dodge notifies once (cleared to 0 tables); spoofed w101 import
        //    fails and delivers 0 notifications.
        let sel_dodge: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "dodge" }).to_string(),
            9004,
        ))
        .expect("sel dodge");
        assert_eq!(sel_dodge["ok"], true, "{sel_dodge}");
        assert_eq!(sel_dodge["knowledge"]["subscribers_notified"], 1);
        let poll2: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-poll-subscriber",
                    "subscriber_id": "kn-qual",
                })
                .to_string(),
                9005,
            ),
        )
        .expect("poll2");
        assert_eq!(poll2["delivered_count"], 1, "{poll2}");
        assert_eq!(poll2["notifications"][0]["knowledge"]["game_id"], "dodge");
        assert_eq!(poll2["notifications"][0]["knowledge"]["tables_loaded"], 0);

        let spoof: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-load-workspace-knowledge",
                    "game_id": "dodge",
                    "workspace_dir": w101_dir.to_string_lossy(),
                })
                .to_string(),
                9006,
            ),
        )
        .expect("spoof");
        assert_eq!(spoof["ok"], false, "{spoof}");
        let poll3: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-poll-subscriber",
                    "subscriber_id": "kn-qual",
                })
                .to_string(),
                9007,
            ),
        )
        .expect("poll3");
        assert_eq!(poll3["delivered_count"], 0, "{poll3}");

        // 4. Unsubscribe drops the receiver cleanly so subsequent switch notifies 0 subscribers.
        let unsub: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "data-unsubscribe",
                    "subscriber_id": "kn-qual",
                })
                .to_string(),
                9008,
            ),
        )
        .expect("unsub");
        assert_eq!(unsub["ok"], true);
        let sel_w101_after: serde_json::Value = serde_json::from_str(&host.handle_command(
            &serde_json::json!({ "command": "adapter-select", "slug": "w101" }).to_string(),
            9009,
        ))
        .expect("sel w101 after");
        assert_eq!(sel_w101_after["knowledge"]["subscribers_notified"], 0);
    }

    #[test]
    fn pipe_data_poll_subscriber_retains_lookahead_across_backlogs_64_65_66_and_130() {
        use maelstrom_core::data_service::DataTopic;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let w101_dir = repo_games.join("w101");
        let mut host = RustJobDeckHost::open(tmp.path(), Some(repo_games.clone()), None, 10_000)
            .expect("host");

        let mut ts = 10_001u64;
        for (case_idx, &(backlog, expected_pages)) in [
            (64usize, &[(64usize, false), (0, false)][..]),
            (65usize, &[(64usize, true), (1, false), (0, false)][..]),
            (66usize, &[(64usize, true), (2, false), (0, false)][..]),
            (
                130usize,
                &[(64usize, true), (64, true), (2, false), (0, false)][..],
            ),
        ]
        .iter()
        .enumerate()
        {
            let fast_id = format!("fast-{case_idx}-{backlog}");
            let slow_id = format!("slow-{case_idx}-{backlog}");

            for sid in [&fast_id, &slow_id] {
                let sub: serde_json::Value = serde_json::from_str(
                    &host.handle_command(
                        &serde_json::json!({
                            "command": "data-subscribe",
                            "subscriber_id": sid,
                            "topic_mask": DataTopic::Knowledge as u32,
                        })
                        .to_string(),
                        ts,
                    ),
                )
                .expect("subscribe");
                ts += 1;
                assert_eq!(sub["ok"], true, "{sub}");
            }

            // A rejected mismatched import must deliver 0 messages to both fast and slow readers.
            let sel_dodge: serde_json::Value = serde_json::from_str(&host.handle_command(
                &serde_json::json!({ "command": "adapter-select", "slug": "dodge" }).to_string(),
                ts,
            ))
            .expect("sel dodge baseline");
            ts += 1;
            assert_eq!(sel_dodge["ok"], true, "{sel_dodge}");
            // Drain the baseline switch from both readers so the backlog count starts cleanly at 0.
            for sid in [&fast_id, &slow_id] {
                let _: serde_json::Value = serde_json::from_str(
                    &host.handle_command(
                        &serde_json::json!({
                            "command": "data-poll-subscriber",
                            "subscriber_id": sid,
                        })
                        .to_string(),
                        ts,
                    ),
                )
                .expect("drain baseline");
                ts += 1;
            }

            let rejected: serde_json::Value = serde_json::from_str(
                &host.handle_command(
                    &serde_json::json!({
                        "command": "data-load-workspace-knowledge",
                        "game_id": "dodge",
                        "workspace_dir": w101_dir.to_string_lossy(),
                    })
                    .to_string(),
                    ts,
                ),
            )
            .expect("rejected import");
            ts += 1;
            assert_eq!(rejected["ok"], false, "{rejected}");

            // Push exactly `backlog` valid knowledge commits while polling `fast` after every
            // commit and leaving `slow` untouched until the entire batch completes.
            let mut fast_seqs = Vec::with_capacity(backlog);
            for i in 0..backlog {
                let slug = if i % 2 == 0 { "minecraft" } else { "dodge" };
                let resp: serde_json::Value = serde_json::from_str(&host.handle_command(
                    &serde_json::json!({ "command": "adapter-select", "slug": slug }).to_string(),
                    ts,
                ))
                .expect("valid switch");
                ts += 1;
                assert_eq!(resp["ok"], true, "{resp}");
                assert_eq!(resp["knowledge"]["subscribers_notified"], 2, "{resp}");

                let poll_fast: serde_json::Value = serde_json::from_str(
                    &host.handle_command(
                        &serde_json::json!({
                            "command": "data-poll-subscriber",
                            "subscriber_id": &fast_id,
                        })
                        .to_string(),
                        ts,
                    ),
                )
                .expect("poll fast");
                ts += 1;
                assert_eq!(poll_fast["ok"], true, "{poll_fast}");
                assert_eq!(poll_fast["delivered_count"], 1, "{poll_fast}");
                assert_eq!(poll_fast["truncated"], false, "{poll_fast}");
                let seq = poll_fast["notifications"][0]["sequence"]
                    .as_u64()
                    .expect("fast sequence");
                fast_seqs.push(seq);
            }
            assert_eq!(fast_seqs.len(), backlog);

            // Now paginate `slow` and verify exact page sizes, `truncated` flags, and
            // 1-for-1 sequence parity with zero dropped or duplicated sequence numbers.
            let mut slow_seqs = Vec::with_capacity(backlog);
            for (page_idx, &(expected_count, expected_truncated)) in
                expected_pages.iter().enumerate()
            {
                let poll_slow: serde_json::Value = serde_json::from_str(
                    &host.handle_command(
                        &serde_json::json!({
                            "command": "data-poll-subscriber",
                            "subscriber_id": &slow_id,
                        })
                        .to_string(),
                        ts,
                    ),
                )
                .expect("poll slow");
                ts += 1;
                assert_eq!(poll_slow["ok"], true, "{poll_slow}");
                assert_eq!(
                    poll_slow["delivered_count"].as_u64(),
                    Some(expected_count as u64),
                    "backlog={backlog} page={page_idx} resp={poll_slow}"
                );
                assert_eq!(
                    poll_slow["truncated"].as_bool(),
                    Some(expected_truncated),
                    "backlog={backlog} page={page_idx} resp={poll_slow}"
                );
                let items = poll_slow["notifications"]
                    .as_array()
                    .expect("notifications array");
                for item in items {
                    slow_seqs.push(item["sequence"].as_u64().expect("slow sequence"));
                }
            }
            assert_eq!(
                slow_seqs, fast_seqs,
                "slow reader must observe exact same sequence list as fast reader for backlog={backlog}"
            );

            for sid in [&fast_id, &slow_id] {
                let unsub: serde_json::Value = serde_json::from_str(
                    &host.handle_command(
                        &serde_json::json!({
                            "command": "data-unsubscribe",
                            "subscriber_id": sid,
                        })
                        .to_string(),
                        ts,
                    ),
                )
                .expect("unsubscribe");
                ts += 1;
                assert_eq!(unsub["ok"], true, "{unsub}");
            }
        }
    }

    #[test]
    fn pipe_data_subscriber_unsubscribe_reuse_and_lookahead_isolation() {
        use maelstrom_core::data_service::DataTopic;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 20_000).expect("host");
        let mut ts = 20_001u64;

        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        // Baseline: start on dodge, register two independent Knowledge subscribers.
        assert_eq!(
            call(serde_json::json!({ "command": "adapter-select", "slug": "dodge" }))["ok"],
            true
        );
        for sid in ["sub-a", "sub-b"] {
            let sub = call(serde_json::json!({
                "command": "data-subscribe",
                "subscriber_id": sid,
                "topic_mask": DataTopic::Knowledge as u32,
            }));
            assert_eq!(sub["ok"], true, "{sub}");
        }
        assert_eq!(
            call(serde_json::json!({ "command": "data-knowledge-summary" }))
                ["knowledge_subscribers"],
            2
        );

        // Queue 66 valid knowledge commits so both subscribers cross the 64-item page boundary.
        for i in 0..66usize {
            let slug = if i % 2 == 0 { "minecraft" } else { "dodge" };
            let resp = call(serde_json::json!({ "command": "adapter-select", "slug": slug }));
            assert_eq!(resp["ok"], true, "{resp}");
            assert_eq!(resp["knowledge"]["subscribers_notified"], 2, "{resp}");
        }

        // Both subscribers poll page 1 (64 items, truncated=true), populating each entry's
        // independent retained lookahead slot (item #65) with item #66 still in each receiver.
        let a_page1 = call(serde_json::json!({
            "command": "data-poll-subscriber",
            "subscriber_id": "sub-a",
        }));
        assert_eq!(a_page1["delivered_count"], 64, "{a_page1}");
        assert_eq!(a_page1["truncated"], true, "{a_page1}");
        let last_page1_seq = a_page1["notifications"][63]["sequence"]
            .as_u64()
            .expect("page1 last seq");

        let b_page1 = call(serde_json::json!({
            "command": "data-poll-subscriber",
            "subscriber_id": "sub-b",
        }));
        assert_eq!(b_page1["delivered_count"], 64, "{b_page1}");
        assert_eq!(b_page1["truncated"], true, "{b_page1}");
        assert_eq!(
            b_page1["notifications"][63]["sequence"].as_u64(),
            Some(last_page1_seq)
        );

        // Unsubscribe `sub-a` while its lookahead slot and channel still hold 2 unread updates.
        let unsub_a = call(serde_json::json!({
            "command": "data-unsubscribe",
            "subscriber_id": "sub-a",
        }));
        assert_eq!(unsub_a["ok"], true, "{unsub_a}");
        assert_eq!(unsub_a["active_subscribers"], 1, "{unsub_a}");

        // Synchronous pruning: `knowledge_subscribers` drops immediately to 1 BEFORE any publish.
        let summary_after_unsub = call(serde_json::json!({ "command": "data-knowledge-summary" }));
        assert_eq!(
            summary_after_unsub["knowledge_subscribers"], 1,
            "{summary_after_unsub}"
        );
        let poll_gone = call(serde_json::json!({
            "command": "data-poll-subscriber",
            "subscriber_id": "sub-a",
        }));
        assert_eq!(poll_gone["ok"], false, "{poll_gone}");

        // Re-subscribe using the exact same subscriber_id `sub-a`.
        let resub_a = call(serde_json::json!({
            "command": "data-subscribe",
            "subscriber_id": "sub-a",
            "topic_mask": DataTopic::Knowledge as u32,
        }));
        assert_eq!(resub_a["ok"], true, "{resub_a}");
        assert_eq!(resub_a["active_subscribers"], 2, "{resub_a}");
        // Count must be 2 (not 3 from a leaked dead Sender).
        let summary_after_resub = call(serde_json::json!({ "command": "data-knowledge-summary" }));
        assert_eq!(
            summary_after_resub["knowledge_subscribers"], 2,
            "{summary_after_resub}"
        );

        // Reused `sub-a` must NOT inherit the old lookahead or unread backlog.
        let a_fresh_poll = call(serde_json::json!({
            "command": "data-poll-subscriber",
            "subscriber_id": "sub-a",
        }));
        assert_eq!(a_fresh_poll["delivered_count"], 0, "{a_fresh_poll}");
        assert_eq!(a_fresh_poll["truncated"], false, "{a_fresh_poll}");

        // Sibling `sub-b` retains its own lookahead and drains the exact remaining 2 sequences.
        let b_page2 = call(serde_json::json!({
            "command": "data-poll-subscriber",
            "subscriber_id": "sub-b",
        }));
        assert_eq!(b_page2["delivered_count"], 2, "{b_page2}");
        assert_eq!(b_page2["truncated"], false, "{b_page2}");
        assert_eq!(
            b_page2["notifications"][0]["sequence"].as_u64(),
            Some(last_page1_seq + 1)
        );
        assert_eq!(
            b_page2["notifications"][1]["sequence"].as_u64(),
            Some(last_page1_seq + 2)
        );

        // One fresh commit notifies both reused `sub-a` and `sub-b` with the next sequence only.
        let next_commit = call(serde_json::json!({
            "command": "adapter-select",
            "slug": "minecraft",
        }));
        assert_eq!(next_commit["ok"], true, "{next_commit}");
        assert_eq!(next_commit["knowledge"]["subscribers_notified"], 2);
        for sid in ["sub-a", "sub-b"] {
            let poll = call(serde_json::json!({
                "command": "data-poll-subscriber",
                "subscriber_id": sid,
            }));
            assert_eq!(poll["delivered_count"], 1, "sid={sid} {poll}");
            assert_eq!(poll["truncated"], false, "sid={sid} {poll}");
            assert_eq!(
                poll["notifications"][0]["sequence"].as_u64(),
                Some(last_page1_seq + 3),
                "sid={sid} {poll}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_named_pipe_accept_exits_quiescently_on_stop_file_without_client_and_blocks_post_stop_command(
    ) {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        use std::time::{Duration, Instant};

        let tmp = tempfile::tempdir().expect("tempdir");
        let stop_file = tmp.path().join("host.stop");
        let pipe = format!(
            r"\\.\pipe\MaelstromStopFileQuiescent_{}",
            std::process::id()
        );
        let pipe_server = pipe.clone();
        let stop_for_server = stop_file.clone();
        let handler_calls = Arc::new(AtomicUsize::new(0));
        let handler_calls_srv = Arc::clone(&handler_calls);

        let server_handle = std::thread::spawn(move || {
            serve_single_named_pipe_request_until(
                &pipe_server,
                Some(stop_for_server.as_path()),
                |_| {
                    handler_calls_srv.fetch_add(1, Ordering::SeqCst);
                    r#"{"ok":true}"#.to_string()
                },
            )
        });

        // Give the server thread time to enter pending `ConnectNamedPipe`.
        std::thread::sleep(Duration::from_millis(80));
        let started = Instant::now();
        std::fs::write(&stop_file, b"stop").expect("write stop file");

        let served = server_handle
            .join()
            .expect("server join")
            .expect("quiescent shutdown must return Ok");
        let elapsed = started.elapsed();
        assert!(
            !served,
            "stop-file shutdown must report served=false when no client was handled"
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "quiescent stop-file shutdown took too long: {elapsed:?}"
        );
        assert_eq!(
            handler_calls.load(Ordering::SeqCst),
            0,
            "handler must not execute during idle stop-file shutdown"
        );

        // If `stop_file` already exists before accept starts, return immediately without
        // accepting or executing any command.
        let pre_stopped = serve_single_named_pipe_request_until(&pipe, Some(&stop_file), |_| {
            handler_calls.fetch_add(1, Ordering::SeqCst);
            r#"{"ok":true}"#.to_string()
        })
        .expect("pre-stopped call returns Ok");
        assert!(!pre_stopped);
        assert_eq!(handler_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn mpck_pack_workspace_auto_discovers_and_invokes_w101_fetch_quest_planner_wasm_sidecar() {
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let w101_dir = repo_games.join("w101");
        let mpck_out = tmp.path().join("w101_quest_pack.mpck");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 30_000).expect("host");
        let mut ts = 30_001u64;
        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        // 1. Selecting w101 advertises `w101_fetch_quest_planner` in discovered sidecars.
        let sel = call(serde_json::json!({ "command": "adapter-select", "slug": "w101" }));
        assert_eq!(sel["ok"], true, "{sel}");
        let sidecars = sel["sidecars"].as_array().expect("sidecars array");
        assert!(
            sidecars
                .iter()
                .any(|s| s["blob_id"] == "w101_fetch_quest_planner"),
            "w101 sidecars must advertise w101_fetch_quest_planner: {sel}"
        );

        // 2. Packing w101 auto-discovers and pins sidecars, then verifies + preflights them.
        let packed = call(serde_json::json!({
            "command": "mpck-pack-workspace",
            "slug": "w101",
            "output_path": mpck_out.to_string_lossy(),
        }));
        assert_eq!(packed["ok"], true, "{packed}");
        let verify_sc = call(serde_json::json!({
            "command": "mpck-verify-sidecars",
            "path": mpck_out.to_string_lossy(),
            "sidecar_root": w101_dir.to_string_lossy(),
        }));
        assert_eq!(verify_sc["ok"], true, "{verify_sc}");

        let mut invoke = |payload: &str| -> serde_json::Value {
            let resp = call(serde_json::json!({
                "command": "mpck-invoke-wasm",
                "mpck_path": mpck_out.to_string_lossy(),
                "workspace_dir": w101_dir.to_string_lossy(),
                "blob_id": "w101_fetch_quest_planner",
                "payload": payload,
            }));
            assert_eq!(resp["ok"], true, "mpck-invoke-wasm failed: {resp}");
            let inner = resp["output"].as_str().expect("output string");
            serde_json::from_str(inner)
                .unwrap_or_else(|e| panic!("invalid JSON from WAT sidecar '{inner}': {e}"))
        };

        // Positive progression: Navigate -> Interact -> Dialogue -> Completed (journal advance).
        let nav = invoke(
            r#"{"window_focused":true,"user_takeover_active":false,"loading":false,"in_combat":false,"health_ratio":0.9,"mana_ratio":0.8,"objective_text":"Talk To Merle Ambrose","steps_used":0,"max_total_steps":3}"#,
        );
        assert_eq!(nav["ok"], true, "{nav}");
        assert_eq!(nav["phase"], "NavigateToTarget");
        assert_eq!(nav["physical_input_dispatched"], false);

        let interact = invoke(
            r#"{"window_focused":true,"user_takeover_active":false,"loading":false,"in_combat":false,"health_ratio":0.9,"mana_ratio":0.8,"arrived_at_target":true,"steps_used":1,"max_total_steps":3}"#,
        );
        assert_eq!(interact["ok"], true, "{interact}");
        assert_eq!(interact["phase"], "InteractPrompt");

        let dlg = invoke(
            r#"{"window_focused":true,"user_takeover_active":false,"loading":false,"in_combat":false,"health_ratio":0.9,"mana_ratio":0.8,"dialogue_open":true,"steps_used":2,"max_total_steps":3}"#,
        );
        assert_eq!(dlg["ok"], true, "{dlg}");
        assert_eq!(dlg["phase"], "PageDialogue");

        let done = invoke(
            r#"{"window_focused":true,"user_takeover_active":false,"loading":false,"in_combat":false,"health_ratio":0.9,"mana_ratio":0.8,"journal_advanced":true,"steps_used":2,"max_total_steps":3}"#,
        );
        assert_eq!(done["ok"], true, "{done}");
        assert_eq!(done["phase"], "Completed");
        assert_eq!(done["verified_postcondition"], true);

        // Negatives: combat interruption (compact, spaced colon, pretty-printed, and nested-field
        // spoofing must all produce identical CombatOrUnknownCombat), exhausted step budget,
        // missing required safety fields, malformed JSON, and empty payload.
        let combat_compact = invoke(
            r#"{"window_focused":true,"user_takeover_active":false,"loading":false,"in_combat":true,"health_ratio":0.9,"mana_ratio":0.8,"objective_text":"Talk To Merle Ambrose","steps_used":1,"max_total_steps":3}"#,
        );
        let combat_spaced = invoke(
            r#"{"window_focused": true, "user_takeover_active": false, "loading": false, "in_combat": true, "health_ratio": 0.9, "mana_ratio": 0.8, "objective_text": "Talk To Merle Ambrose", "steps_used": 1, "max_total_steps": 3}"#,
        );
        let combat_pretty = invoke(
            "{\n  \"window_focused\" : true,\n  \"user_takeover_active\" : false,\n  \"loading\" : false,\n  \"meta\" : { \"in_combat\" : false, \"arr\" : [1, 2] },\n  \"objective_text\" : \"Talk To \\\"in_combat\\\":false\",\n  \"in_combat\" : true,\n  \"health_ratio\" : 0.9,\n  \"mana_ratio\" : 0.8\n}",
        );
        for (label, resp) in [
            ("compact", combat_compact),
            ("spaced", combat_spaced),
            ("pretty+nested+escaped", combat_pretty),
        ] {
            assert_eq!(resp["ok"], false, "{label}: {resp}");
            assert_eq!(resp["reason"], "CombatOrUnknownCombat", "{label}: {resp}");
        }

        // Missing required safety fields must fail closed identically to native FetchQuestPlanner.
        let missing_combat = invoke(
            r#"{"window_focused": true, "user_takeover_active": false, "loading": false, "health_ratio": 0.9, "mana_ratio": 0.8, "objective_text": "Talk To Merle Ambrose"}"#,
        );
        assert_eq!(missing_combat["ok"], false, "{missing_combat}");
        assert_eq!(missing_combat["reason"], "CombatOrUnknownCombat");

        let missing_loading = invoke(
            r#"{"window_focused": true, "user_takeover_active": false, "in_combat": false, "health_ratio": 0.9, "mana_ratio": 0.8, "objective_text": "Talk To Merle Ambrose"}"#,
        );
        assert_eq!(missing_loading["ok"], false, "{missing_loading}");
        assert_eq!(missing_loading["reason"], "LoadingOrUnknownLoading");

        let missing_vitals = invoke(
            r#"{"window_focused": true, "user_takeover_active": false, "loading": false, "in_combat": false, "objective_text": "Talk To Merle Ambrose"}"#,
        );
        assert_eq!(missing_vitals["ok"], false, "{missing_vitals}");
        assert_eq!(missing_vitals["reason"], "UnreadVitals");

        let missing_focus = invoke(
            r#"{"user_takeover_active": false, "loading": false, "in_combat": false, "health_ratio": 0.9, "mana_ratio": 0.8, "objective_text": "Talk To Merle Ambrose"}"#,
        );
        assert_eq!(missing_focus["ok"], false, "{missing_focus}");
        assert_eq!(missing_focus["reason"], "FocusLost");

        let budget = invoke(
            r#"{"window_focused": true, "user_takeover_active": false, "loading": false, "in_combat": false, "health_ratio": 0.9, "mana_ratio": 0.8, "objective_text": "Talk To Merle Ambrose", "steps_used": 3, "max_total_steps": 3}"#,
        );
        assert_eq!(budget["ok"], false, "{budget}");
        assert_eq!(budget["reason"], "StepBudgetExhausted");

        let bad_json = invoke(r#"{"in_combat": false"#);
        assert_eq!(bad_json["ok"], false, "{bad_json}");
        assert_eq!(bad_json["reason"], "InvalidJsonPayload");

        let empty = invoke("");
        assert_eq!(empty["ok"], false, "{empty}");
        assert_eq!(empty["reason"], "UnsupportedOrMissingObjective");
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn w101_fetch_quest_plan_step_persists_multi_tick_budget_combat_interruption_and_journal_advance(
    ) {
        use maelstrom_w101::fetch_quest_planner::{
            FetchQuestObservation, FetchQuestPermission, FetchQuestPlannerConfig,
        };
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 31_000).expect("host");
        let mut ts = 31_001u64;
        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        let mut cfg = FetchQuestPlannerConfig::observe_pinned(
            "build-sha-pinned",
            4242,
            9999,
            "corr-budget-1",
            VerifiedQuestAllowlist {
                allow_mainline: true,
                ..VerifiedQuestAllowlist::default()
            },
        );
        cfg.permission = FetchQuestPermission::Play;
        cfg.max_total_steps = 3;

        let base_obs = |now_ms: u64| FetchQuestObservation {
            now_ms,
            build_hash: "build-sha-pinned".to_string(),
            target_pid: Some(4242),
            target_hwnd: Some(9999),
            window_focused: true,
            user_takeover_active: false,
            loading: Some(false),
            in_combat: Some(false),
            health_ratio: Some(0.95),
            mana_ratio: Some(0.85),
            quest_title: Some("The Great Search".to_string()),
            quest_id: None,
            stage_id: None,
            is_mainline: Some(true),
            objective_text: Some("Talk To Merle Ambrose in The Commons".to_string()),
            objective_observed_ms: now_ms.saturating_sub(100),
            quest_completed: false,
            fresh_arrow_screen_rad: None,
            arrived_at_target: false,
            interaction_prompt: None,
            dialogue_open: false,
            dialogue_text: None,
            dialogue_is_final: false,
            reward_screen_visible: false,
            offered_initial_objective: None,
        };

        // 1. Multi-tick budget accumulates across 3 calls in the same correlation_id, then halts on 4th.
        for expected_step in 1..=3u64 {
            let resp = call(serde_json::json!({
                "command": "w101-fetch-quest-plan-step",
                "config": cfg,
                "observation": base_obs(1_000 + expected_step * 500),
            }));
            assert_eq!(resp["ok"], true, "step {expected_step}: {resp}");
            assert_eq!(resp["steps_used"], expected_step, "{resp}");
            assert_eq!(resp["max_total_steps"], 3, "{resp}");
        }
        let exhausted = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "observation": base_obs(3_000),
        }));
        assert_eq!(exhausted["ok"], false, "{exhausted}");
        assert_eq!(exhausted["decision"]["Halted"], "StepBudgetExhausted");

        // 2. Mutating config mid-correlation without reset_session=true must fail closed.
        let mut mutated_cfg = cfg.clone();
        mutated_cfg.max_total_steps = 10;
        let mismatch = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": mutated_cfg,
            "observation": base_obs(3_500),
        }));
        assert_eq!(mismatch["ok"], false, "{mismatch}");

        // 3. Fresh correlation verifies combat interruption halts cleanly.
        let mut combat_cfg = cfg.clone();
        combat_cfg.correlation_id = "corr-combat-1".to_string();
        let mut combat_obs = base_obs(4_000);
        combat_obs.in_combat = Some(true);
        let combat_resp = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": combat_cfg,
            "observation": combat_obs,
        }));
        assert_eq!(combat_resp["ok"], false, "{combat_resp}");
        assert_eq!(combat_resp["decision"]["Halted"], "CombatOrUnknownCombat");

        // 4. Full verified journal-advance cycle across multiple ticks in one correlation.
        let mut cycle_cfg = cfg.clone();
        cycle_cfg.correlation_id = "corr-journal-1".to_string();
        cycle_cfg.max_total_steps = 8;

        let t1 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cycle_cfg,
            "observation": base_obs(5_000),
        }));
        assert_eq!(t1["ok"], true, "{t1}");
        assert_eq!(t1["phase"], "NavigateToTarget");

        let mut obs2 = base_obs(5_500);
        obs2.arrived_at_target = true;
        obs2.interaction_prompt = Some("Press X to Talk".to_string());
        let t2 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cycle_cfg,
            "observation": obs2,
        }));
        assert_eq!(t2["ok"], true, "{t2}");
        assert_eq!(t2["phase"], "InteractPrompt");

        let mut obs3 = base_obs(6_000);
        obs3.arrived_at_target = true;
        obs3.dialogue_open = true;
        obs3.dialogue_text = Some("Well done, young wizard!".to_string());
        obs3.dialogue_is_final = true;
        let t3 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cycle_cfg,
            "observation": obs3,
        }));
        assert_eq!(t3["ok"], true, "{t3}");
        assert_eq!(t3["phase"], "VerifyJournalAdvance");

        let mut obs4 = base_obs(6_500);
        obs4.objective_text = Some("Go To Unicorn Way".to_string());
        let t4 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cycle_cfg,
            "observation": obs4,
        }));
        assert_eq!(t4["ok"], true, "{t4}");
        assert_eq!(t4["phase"], "Completed");
        assert_eq!(t4["decision"]["Completed"]["verified_postcondition"], true);

        // 4b. Unrelated tracked quest showing the exact same journal text change in
        //     VerifyJournalAdvance must fail closed as TrackedQuestMismatch (never Completed).
        let mut mismatch_cfg = cfg.clone();
        mismatch_cfg.correlation_id = "corr-unrelated-quest-1".to_string();
        mismatch_cfg.max_total_steps = 8;
        assert_eq!(
            call(serde_json::json!({
                "command": "w101-fetch-quest-plan-step",
                "config": mismatch_cfg,
                "observation": base_obs(7_000),
            }))["phase"],
            "NavigateToTarget"
        );
        let mut turn_in = base_obs(7_500);
        turn_in.dialogue_open = true;
        turn_in.dialogue_text = Some("Well done, young wizard!".to_string());
        turn_in.dialogue_is_final = true;
        assert_eq!(
            call(serde_json::json!({
                "command": "w101-fetch-quest-plan-step",
                "config": mismatch_cfg,
                "observation": turn_in,
            }))["phase"],
            "VerifyJournalAdvance"
        );
        let mut unrelated_change = base_obs(8_000);
        unrelated_change.quest_title = Some("Unrelated Side Quest".to_string());
        unrelated_change.objective_text = Some("Go To Unicorn Way".to_string());
        let unrelated_resp = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": mismatch_cfg,
            "observation": unrelated_change,
        }));
        assert_eq!(unrelated_resp["ok"], false, "{unrelated_resp}");
        assert_eq!(unrelated_resp["phase"], "Halted", "{unrelated_resp}");
        assert_eq!(
            unrelated_resp["decision"]["Halted"]["TrackedQuestMismatch"]["observed"],
            "Unrelated Side Quest",
            "{unrelated_resp}"
        );

        // 5. Cross-game adapter-select clears all W101 quest planner sessions.
        assert_eq!(
            call(serde_json::json!({ "command": "adapter-select", "slug": "w101" }))["ok"],
            true
        );
        assert_eq!(
            call(serde_json::json!({ "command": "adapter-select", "slug": "dodge" }))["ok"],
            true
        );
        let reset = call(serde_json::json!({ "command": "w101-fetch-quest-reset" }));
        assert_eq!(reset["active_sessions"], 0, "{reset}");
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn resident_journal_producer_flows_stable_ids_and_timestamps_into_fetch_quest_planner_and_fails_closed_without_ids(
    ) {
        use maelstrom_core::data_service::DataTopic;
        use maelstrom_w101::fetch_quest_planner::{FetchQuestPermission, FetchQuestPlannerConfig};
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 40_000).expect("host");
        // Seed observed vitals in resident Resources (required non-null by FetchQuestPlanner).
        host.data_server.publish_observed_vitals_with_identity(
            Some(maelstrom_core::data_service::ObservationIdentity {
                observation_id: "vitals-4242".to_string(),
                game_id: "w101".to_string(),
                provider_id: "test-sensors".to_string(),
                provider_present: true,
                target_pid: Some(4242),
                target_hwnd: Some(9999),
                captured_ms: 4_999,
            }),
            Some(0.95),
            Some(0.88),
            None,
        );
        let mut ts = 40_001u64;
        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        // Subscribe to Context so we verify tracked_quest flows to real pipe subscribers too.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-subscribe",
                "subscriber_id": "journal-sub",
                "topic_mask": DataTopic::Context as u32,
            }))["ok"],
            true
        );

        let mut cfg = FetchQuestPlannerConfig::observe_pinned(
            "build-sha-pinned",
            4242,
            9999,
            "corr-resident-journal-1",
            VerifiedQuestAllowlist {
                allow_mainline: true,
                ..VerifiedQuestAllowlist::default()
            },
        );
        cfg.permission = FetchQuestPermission::Play;

        // 1. Ingest recorded journal snapshot with stable quest_id, stage_id, and observed_ms.
        let ing1 = call(serde_json::json!({
            "command": "data-ingest-adapter-snapshot",
            "merge_provider_slot": true,
            "snapshot": {
                "identity": {
                    "observation_id": "rec-j-1",
                    "game_id": "w101",
                    "provider_id": "recorded-journal",
                    "provider_present": true,
                    "target_pid": 4242,
                    "target_hwnd": 9999,
                    "captured_ms": 5_000
                },
                "booleans": {
                    "loading": false,
                    "in_combat": false,
                    "dialogue_open": false
                },
                "tracked_quest": {
                    "quest_id": "quest-A",
                    "stage_id": "stage-x",
                    "quest_title": "The Great Search",
                    "objective_text": "Talk To Merle Ambrose in The Commons",
                    "observed_ms": 5_000,
                    "quest_completed": false,
                    "source": "recorded-journal"
                }
            }
        }));
        assert_eq!(ing1["ok"], true, "{ing1}");

        // Verify pushed subscriber delivery carries exact quest_id, stage_id, and observed_ms.
        let poll = call(serde_json::json!({
            "command": "data-poll-subscriber",
            "subscriber_id": "journal-sub",
        }));
        assert_eq!(poll["delivered_count"], 1, "{poll}");
        assert_eq!(
            poll["notifications"][0]["context"]["tracked_quest"]["quest_id"],
            "quest-A"
        );
        assert_eq!(
            poll["notifications"][0]["context"]["tracked_quest"]["stage_id"],
            "stage-x"
        );
        assert_eq!(
            poll["notifications"][0]["context"]["tracked_quest"]["observed_ms"],
            5_000
        );

        // 2. Step planner directly from resident Context (navigate -> final turn-in -> VerifyJournalAdvance).
        let step1 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_200,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step1["ok"], true, "{step1}");
        assert_eq!(step1["phase"], "NavigateToTarget", "{step1}");

        // Turn-in observation via resident Context (dialogue_open=true).
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "rec-j-2",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_400
                    },
                    "booleans": {
                        "loading": false,
                        "in_combat": false,
                        "dialogue_open": true
                    },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-x",
                        "quest_title": "The Great Search",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_400,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step2 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_500,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
            "arrived_at_target": true,
            "dialogue_text": "Well done!",
            "dialogue_is_final": true,
            "reward_screen_visible": true,
        }));
        assert_eq!(step2["ok"], true, "{step2}");
        assert_eq!(step2["phase"], "VerifyJournalAdvance", "{step2}");

        // 3. OCR-only producer publishes changed objective text WITHOUT quest_id/stage_id:
        //    resident planner MUST NOT count this as verified completion (stays AwaitVerification).
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "ocr-j-3",
                        "game_id": "w101",
                        "provider_id": "rust-host-sensors:ocr",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_700
                    },
                    "tracked_quest": {
                        "objective_text": "Go To Unicorn Way",
                        "observed_ms": 5_700,
                        "source": "sensor:ocr"
                    }
                }
            }))["ok"],
            true
        );
        let step3_ocr = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_800,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step3_ocr["phase"], "VerifyJournalAdvance", "{step3_ocr}");

        // 4. Fresh recorded journal snapshot for quest-A advances stage-x -> stage-y even with
        //    identical objective text -> reaches verified Completed with both stage IDs preserved!
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "rec-j-4",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 6_000
                    },
                    "booleans": {
                        "loading": false,
                        "in_combat": false,
                        "dialogue_open": false
                    },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-y",
                        "quest_title": "The Great Search",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 6_000,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step4_done = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 6_100,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step4_done["ok"], true, "{step4_done}");
        assert_eq!(step4_done["phase"], "Completed", "{step4_done}");
        assert_eq!(step4_done["decision"]["Completed"]["quest_id"], "quest-A");
        assert_eq!(
            step4_done["decision"]["Completed"]["previous_stage_id"],
            "stage-x"
        );
        assert_eq!(
            step4_done["decision"]["Completed"]["next_stage_id"],
            "stage-y"
        );
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn stale_cached_peer_journal_in_newer_envelope_does_not_block_coach_stage_advance() {
        use maelstrom_w101::fetch_quest_planner::{FetchQuestPermission, FetchQuestPlannerConfig};
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 41_000).expect("host");
        host.data_server.publish_observed_vitals_with_identity(
            Some(maelstrom_core::data_service::ObservationIdentity {
                observation_id: "vitals-4242".to_string(),
                game_id: "w101".to_string(),
                provider_id: "test-sensors".to_string(),
                provider_present: true,
                target_pid: Some(4242),
                target_hwnd: Some(9999),
                captured_ms: 1_795_762_289_000,
            }),
            Some(0.92),
            Some(0.84),
            None,
        );
        let mut ts = 41_001u64;
        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        let mut cfg = FetchQuestPlannerConfig::observe_pinned(
            "build-sha-pinned",
            4242,
            9999,
            "corr-clock-diverge-1",
            VerifiedQuestAllowlist {
                allow_mainline: true,
                ..VerifiedQuestAllowlist::default()
            },
        );
        cfg.permission = FetchQuestPermission::Play;

        let ingest_journal = |call: &mut dyn FnMut(serde_json::Value) -> serde_json::Value,
                              obs_id: &str,
                              provider: &str,
                              captured_ms: u64,
                              observed_ms: u64,
                              stage: &str,
                              dialogue_open: bool| {
            let resp = call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": obs_id,
                        "game_id": "w101",
                        "provider_id": provider,
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": captured_ms
                    },
                    "booleans": {
                        "loading": false,
                        "in_combat": false,
                        "dialogue_open": dialogue_open
                    },
                    "tracked_quest": {
                        "quest_id": "quest-rosa",
                        "stage_id": stage,
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": observed_ms,
                        "quest_completed": false,
                        "source": provider
                    }
                }
            }));
            assert_eq!(resp["ok"], true, "{obs_id}: {resp}");
        };

        // 1. Start cycle at stage-x (t=1795762289936) and advance to VerifyJournalAdvance.
        ingest_journal(
            &mut call,
            "j-1",
            "recorded-journal",
            1_795_762_289_936,
            1_795_762_289_936,
            "stage-x",
            false,
        );
        let s1 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 1_795_762_289_936u64,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(s1["phase"], "NavigateToTarget", "{s1}");

        ingest_journal(
            &mut call,
            "j-2",
            "recorded-journal",
            1_795_762_289_937,
            1_795_762_289_937,
            "stage-x",
            true,
        );
        let s2 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 1_795_762_289_937u64,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
            "arrived_at_target": true,
            "dialogue_text": "Done!",
            "dialogue_is_final": true,
            "reward_screen_visible": true,
        }));
        assert_eq!(s2["phase"], "VerifyJournalAdvance", "{s2}");

        // 2. Peer delivers stale cached stage-x (observed_ms=1795762287941) in a NEWER envelope (950).
        ingest_journal(
            &mut call,
            "stale-peer-1",
            "stale-peer-cache",
            1_795_762_289_950,
            1_795_762_287_941,
            "stage-x",
            false,
        );

        // 3. Authoritative producer delivers fresh stage-y (observed_ms=1795762289940) whose
        //    envelope is older than stale-peer-cache's 950, yet fact clock 940 > 7941 wins!
        ingest_journal(
            &mut call,
            "j-3",
            "recorded-journal",
            1_795_762_289_940,
            1_795_762_289_940,
            "stage-y",
            false,
        );

        // 4. Resident coach observes stage-y (NOT stale cached stage-x) and completes cleanly!
        let s3 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 1_795_762_289_960u64,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(s3["ok"], true, "{s3}");
        assert_eq!(s3["phase"], "Completed", "{s3}");
        assert_eq!(s3["decision"]["Completed"]["previous_stage_id"], "stage-x");
        assert_eq!(s3["decision"]["Completed"]["next_stage_id"], "stage-y");
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn resident_planner_scopes_clock_floor_and_vitals_across_target_switch_and_reads_fresh_stage() {
        use maelstrom_w101::fetch_quest_planner::{FetchQuestPermission, FetchQuestPlannerConfig};
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 42_000).expect("host");
        let mut ts = 42_001u64;
        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        let make_cfg = |pid: u32, hwnd: u64, corr: &str| {
            let mut cfg = FetchQuestPlannerConfig::observe_pinned(
                "build-sha-pinned",
                pid,
                hwnd,
                corr,
                VerifiedQuestAllowlist {
                    allow_mainline: true,
                    ..VerifiedQuestAllowlist::default()
                },
            );
            cfg.permission = FetchQuestPermission::Play;
            cfg
        };
        let cfg_a = make_cfg(4242, 9999, "corr-target-a");
        let cfg_b = make_cfg(5555, 8888, "corr-target-b");

        // 1. Target A ingests vitals + stage-a1 purely over the pipe JSON protocol (no internal hooks).
        let ing_a1 = call(serde_json::json!({
            "command": "data-ingest-adapter-snapshot",
            "merge_provider_slot": true,
            "snapshot": {
                "identity": {
                    "observation_id": "a-1",
                    "game_id": "w101",
                    "provider_id": "recorded-journal",
                    "provider_present": true,
                    "target_pid": 4242,
                    "target_hwnd": 9999,
                    "captured_ms": 5_000
                },
                "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                "observed_vitals": { "health_ratio": 0.95, "mana_ratio": 0.90 },
                "tracked_quest": {
                    "quest_id": "quest-A",
                    "stage_id": "stage-a1",
                    "quest_title": "Red Rosa",
                    "objective_text": "Talk To Merle Ambrose in The Commons",
                    "observed_ms": 5_000,
                    "quest_completed": false,
                    "source": "recorded-journal"
                }
            }
        }));
        assert_eq!(ing_a1["ok"], true, "{ing_a1}");

        let step_a1 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_a,
            "use_resident_context": true,
            "now_ms": 5_050,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step_a1["ok"], true, "{step_a1}");
        assert_eq!(step_a1["phase"], "NavigateToTarget", "{step_a1}");
        assert_eq!(step_a1["resident_context"]["vitals_match_target"], true);

        // Advance Target A to VerifyJournalAdvance.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "a-2",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_100
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": true },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-a1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_100,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step_a2 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_a,
            "use_resident_context": true,
            "now_ms": 5_150,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
            "arrived_at_target": true,
            "dialogue_text": "Well done!",
            "dialogue_is_final": true,
            "reward_screen_visible": true,
        }));
        assert_eq!(step_a2["phase"], "VerifyJournalAdvance", "{step_a2}");

        // 2. Target switch to Target B (different pid/hwnd) at an EARLIER clock (1_000 < 5_100)
        //    WITHOUT vitals: Target B's journal is accepted, AND Target A's vitals MUST NOT leak!
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "b-1",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 5555,
                        "target_hwnd": 8888,
                        "captured_ms": 1_000
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "tracked_quest": {
                        "quest_id": "quest-B",
                        "stage_id": "stage-b1",
                        "quest_title": "Unicorn Way",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 1_000,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step_b_no_vitals = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_b,
            "use_resident_context": true,
            "now_ms": 1_020,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step_b_no_vitals["ok"], false, "{step_b_no_vitals}");
        assert_eq!(step_b_no_vitals["decision"]["Halted"], "UnreadVitals");
        assert_eq!(
            step_b_no_vitals["resident_context"]["vitals_match_target"],
            false
        );

        // 3. Target B supplies its own vitals and runs a complete stage-b1 -> stage-b2 cycle
        //    even while a peer sends a stale stage-b0 (observed_ms=900) in a newer envelope (1_080).
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "b-2",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 5555,
                        "target_hwnd": 8888,
                        "captured_ms": 1_030
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.88, "mana_ratio": 0.77 },
                    "tracked_quest": {
                        "quest_id": "quest-B",
                        "stage_id": "stage-b1",
                        "quest_title": "Unicorn Way",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 1_030,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step_b1 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_b,
            "reset_session": true,
            "use_resident_context": true,
            "now_ms": 1_040,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step_b1["phase"], "NavigateToTarget", "{step_b1}");

        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "b-3",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 5555,
                        "target_hwnd": 8888,
                        "captured_ms": 1_050
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": true },
                    "tracked_quest": {
                        "quest_id": "quest-B",
                        "stage_id": "stage-b1",
                        "quest_title": "Unicorn Way",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 1_050,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step_b2 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_b,
            "use_resident_context": true,
            "now_ms": 1_060,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
            "arrived_at_target": true,
            "dialogue_text": "Done B!",
            "dialogue_is_final": true,
            "reward_screen_visible": true,
        }));
        assert_eq!(step_b2["phase"], "VerifyJournalAdvance", "{step_b2}");

        // Stale cached peer for Target B (observed_ms=900) wrapped in newer envelope (1_080).
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "b-stale-peer",
                        "game_id": "w101",
                        "provider_id": "peer-cache",
                        "provider_present": true,
                        "target_pid": 5555,
                        "target_hwnd": 8888,
                        "captured_ms": 1_080
                    },
                    "tracked_quest": {
                        "quest_id": "quest-B",
                        "stage_id": "stage-b0-stale",
                        "quest_title": "Unicorn Way",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 900,
                        "quest_completed": false,
                        "source": "peer-cache"
                    }
                }
            }))["ok"],
            true
        );
        // Fresh stage-b2 for Target B (observed_ms=1_070 < peer envelope 1_080, yet fact clock 1_070 wins).
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "b-4-fresh",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 5555,
                        "target_hwnd": 8888,
                        "captured_ms": 1_070
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "tracked_quest": {
                        "quest_id": "quest-B",
                        "stage_id": "stage-b2",
                        "quest_title": "Unicorn Way",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 1_070,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step_b3 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_b,
            "use_resident_context": true,
            "now_ms": 1_090,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step_b3["ok"], true, "{step_b3}");
        assert_eq!(step_b3["phase"], "Completed", "{step_b3}");
        assert_eq!(
            step_b3["decision"]["Completed"]["previous_stage_id"],
            "stage-b1"
        );
        assert_eq!(
            step_b3["decision"]["Completed"]["next_stage_id"],
            "stage-b2"
        );

        // 4. Return to Target A: stale full snapshot (observed_ms=4_000 < floor 5_100) fails closed,
        //    then fresh stage-a2 (observed_ms=5_200) + Target A vitals completes Target A's planner!
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "a-3-stale-full",
                        "game_id": "w101",
                        "provider_id": "stale-full-cache",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_180
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.94, "mana_ratio": 0.89 },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-a0-stale",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 4_000,
                        "quest_completed": false,
                        "source": "stale-full-cache"
                    }
                }
            }))["ok"],
            true
        );
        let step_a_stale = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_a,
            "use_resident_context": true,
            "now_ms": 5_190,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(
            step_a_stale["phase"], "VerifyJournalAdvance",
            "{step_a_stale}"
        );
        assert!(
            step_a_stale["resident_context"]["tracked_quest"].is_null(),
            "{step_a_stale}"
        );

        // Fresh Target A stage-a2 arrives and completes Target A's paused session!
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "a-4-fresh",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_200
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-a2",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_200,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let step_a3 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg_a,
            "use_resident_context": true,
            "now_ms": 5_210,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(step_a3["ok"], true, "{step_a3}");
        assert_eq!(step_a3["phase"], "Completed", "{step_a3}");
        assert_eq!(
            step_a3["decision"]["Completed"]["previous_stage_id"],
            "stage-a1"
        );
        assert_eq!(
            step_a3["decision"]["Completed"]["next_stage_id"],
            "stage-a2"
        );
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn queued_fetch_quest_proposal_fails_closed_at_executor_when_mana_observation_is_lost() {
        use maelstrom_w101::fetch_quest_planner::{FetchQuestPermission, FetchQuestPlannerConfig};
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;
        use std::path::Path;

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 43_000).expect("host");
        let mut ts = 43_001u64;
        let mut call = |req: serde_json::Value| -> serde_json::Value {
            let out = host.handle_command(&req.to_string(), ts);
            ts += 1;
            serde_json::from_str(&out).expect("json reply")
        };

        let mut cfg = FetchQuestPlannerConfig::observe_pinned(
            "build-sha-pinned",
            4242,
            9999,
            "corr-exec-mana-1",
            VerifiedQuestAllowlist {
                allow_mainline: true,
                ..VerifiedQuestAllowlist::default()
            },
        );
        cfg.permission = FetchQuestPermission::Play;

        // 1. Ingest resident context with BOTH health and mana observed -> planner queues proposal.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "m-1",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_000
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.95, "mana_ratio": 0.80 },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_000,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );

        let plan = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_050,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(plan["ok"], true, "{plan}");
        let queued_envelope = plan["decision"]["ProposeEnvelope"]["envelope"].clone();
        assert!(!queued_envelope.is_null(), "{plan}");

        // 2. Lose mana observation before execution (health still 0.95, mana becomes null).
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "m-2-lost-mana",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_100
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.95, "mana_ratio": null },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_100,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );

        // 3. Executor-side fn-request-eval with resident context MUST reject queued proposal!
        let eval_lost = call(serde_json::json!({
            "command": "fn-request-eval",
            "slug": "w101",
            "use_resident_context": true,
            "envelope": queued_envelope,
        }));
        assert_eq!(eval_lost["ok"], true, "{eval_lost}");
        assert_eq!(
            eval_lost["receipt"]["outcome"]["kind"], "rejected_precondition",
            "{eval_lost}"
        );
        assert_eq!(eval_lost["receipt"]["outcome"]["failed_index"], 1);
        assert!(
            eval_lost["receipt"]["outcome"]["reason"]
                .as_str()
                .unwrap_or("")
                .contains("vital.mana_ratio"),
            "{eval_lost}"
        );

        // A caller-supplied ratio cannot replace the lost reading.
        let mut claimed = queued_envelope.clone();
        claimed["idempotency_key"] = serde_json::json!("corr-exec-mana-1:claimed");
        let eval_claimed = call(serde_json::json!({
            "command": "fn-request-eval",
            "slug": "w101",
            "use_resident_context": true,
            "ratios": { "vital.mana_ratio": 0.80 },
            "envelope": claimed,
        }));
        assert_eq!(
            eval_claimed["receipt"]["outcome"]["kind"], "rejected_precondition",
            "{eval_claimed}"
        );

        // 4. Restoring mana observation lets a freshly keyed proposal clear preconditions.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "m-3-restored-mana",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_200
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.95, "mana_ratio": 0.75 },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_200,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let plan2 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_250,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        let queued_envelope2 = plan2["decision"]["ProposeEnvelope"]["envelope"].clone();
        let eval_restored = call(serde_json::json!({
            "command": "fn-request-eval",
            "slug": "w101",
            "use_resident_context": true,
            "envelope": queued_envelope2,
        }));
        assert_eq!(eval_restored["ok"], true, "{eval_restored}");
        assert_eq!(eval_restored["physical_input_dispatched"], false);
        assert_eq!(
            eval_restored["receipt"]["outcome"]["kind"], "resolved",
            "{eval_restored}"
        );
        assert_eq!(
            eval_restored["receipt"]["outcome"]["provider"],
            "manifest.skeleton_slots.NavigateToAnchor"
        );
        assert_eq!(
            eval_restored["receipt"]["outcome"]["binding_verified"],
            false
        );

        // 5. Legitimately zero observed mana (0.0) also clears preconditions and resolves as a
        //    Candidate planner intent (non-combat turn-in), distinguishing observed zero from null.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "m-4-zero-mana",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_300
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.95, "mana_ratio": 0.0 },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_300,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let plan3 = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_350,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        let queued_envelope3 = plan3["decision"]["ProposeEnvelope"]["envelope"].clone();
        let eval_zero = call(serde_json::json!({
            "command": "fn-request-eval",
            "slug": "w101",
            "use_resident_context": true,
            "envelope": queued_envelope3,
        }));
        assert_eq!(eval_zero["ok"], true, "{eval_zero}");
        assert_eq!(eval_zero["physical_input_dispatched"], false);
        assert_eq!(
            eval_zero["receipt"]["outcome"]["kind"], "resolved",
            "{eval_zero}"
        );
        assert_eq!(
            eval_zero["receipt"]["outcome"]["provider"],
            "manifest.skeleton_slots.NavigateToAnchor"
        );
        assert_eq!(eval_zero["receipt"]["outcome"]["binding_verified"], false);

        // 6. Planner-emitted `Interact` resolves against W101's Verified requires_functions entry,
        //    while unverified Candidate `NavigateToAnchor` cannot pass verified dry-run actuation.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "m-5-interact-prompt",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 5_400
                    },
                    "active_ui_prompt": "Press X to Talk",
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "observed_vitals": { "health_ratio": 0.95, "mana_ratio": 0.75 },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 5_400,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let plan_interact = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 5_450,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        let interact_env = plan_interact["decision"]["ProposeEnvelope"]["envelope"].clone();
        let eval_interact = call(serde_json::json!({
            "command": "fn-request-eval",
            "slug": "w101",
            "use_resident_context": true,
            "envelope": interact_env,
        }));
        assert_eq!(eval_interact["ok"], true, "{eval_interact}");
        assert_eq!(eval_interact["physical_input_dispatched"], false);
        assert_eq!(
            eval_interact["receipt"]["outcome"]["kind"], "resolved",
            "{eval_interact}"
        );
        assert_eq!(
            eval_interact["receipt"]["outcome"]["provider"],
            "manifest.requires_functions.Interact"
        );
        assert_eq!(
            eval_interact["receipt"]["outcome"]["binding_verified"],
            true
        );

        // Manifest actuation reads `requires_functions` only, so no skeleton slot dispatches, even
        // in dry_run. `AdvanceDialoguePage` carries a trigger; `NavigateToAnchor` has none.
        assert_eq!(
            call(serde_json::json!({
                "command": "lease-acquire",
                "owner": "test-no-input-executor"
            }))["ok"],
            true
        );
        for action_id in ["NavigateToAnchor", "AdvanceDialoguePage"] {
            let refused = call(serde_json::json!({
                "command": "actuate-manifest-action",
                "slug": "w101",
                "hwnd": 9999,
                "action_id": action_id,
                "dry_run": true
            }));
            assert_eq!(refused["ok"], false, "{refused}");
            assert!(
                refused["error"]
                    .as_str()
                    .unwrap_or("")
                    .contains("Missing binding"),
                "{refused}"
            );
        }
        assert_eq!(
            call(serde_json::json!({
                "command": "lease-release"
            }))["ok"],
            true
        );

        // 7. Later frames that carry no gauges leave the old reading behind: past the carry window it
        //    no longer satisfies the executor or reaches the planner.
        assert_eq!(
            call(serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": false,
                "snapshot": {
                    "identity": {
                        "observation_id": "m-6-no-gauges",
                        "game_id": "w101",
                        "provider_id": "recorded-journal",
                        "provider_present": true,
                        "target_pid": 4242,
                        "target_hwnd": 9999,
                        "captured_ms": 11_000
                    },
                    "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                    "tracked_quest": {
                        "quest_id": "quest-A",
                        "stage_id": "stage-1",
                        "quest_title": "Red Rosa",
                        "objective_text": "Talk To Merle Ambrose in The Commons",
                        "observed_ms": 11_000,
                        "quest_completed": false,
                        "source": "recorded-journal"
                    }
                }
            }))["ok"],
            true
        );
        let plan_old = call(serde_json::json!({
            "command": "w101-fetch-quest-plan-step",
            "config": cfg,
            "use_resident_context": true,
            "now_ms": 11_050,
            "build_hash": "build-sha-pinned",
            "window_focused": true,
            "user_takeover_active": false,
            "is_mainline": true,
        }));
        assert_eq!(
            plan_old["resident_context"]["vitals_recent"], false,
            "{plan_old}"
        );
        let mut late = queued_envelope3.clone();
        late["idempotency_key"] = serde_json::json!("corr-exec-mana-1:late");
        let eval_old = call(serde_json::json!({
            "command": "fn-request-eval",
            "slug": "w101",
            "use_resident_context": true,
            "envelope": late,
        }));
        assert_eq!(
            eval_old["receipt"]["outcome"]["kind"], "rejected_precondition",
            "{eval_old}"
        );
        assert!(
            eval_old["receipt"]["outcome"]["reason"]
                .as_str()
                .unwrap_or("")
                .contains("vital."),
            "{eval_old}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn live_dispatch_checks_latches_and_the_target_build() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let games = tmp.path().join("games");
        std::fs::create_dir_all(games.join("mc")).unwrap();
        std::fs::write(
            games.join("mc").join("manifest.json"),
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"mc-1.21.4","requires_functions":{"MoveForward":{"trigger":{"Key":87},"revision":1,"status":"Verified","provenance":"ManualSeed"}}}"#,
        )
        .unwrap();
        let data = tmp.path().join("data");
        let mut host = RustJobDeckHost::open(&data, Some(games), None, 0).expect("host");
        assert!(host
            .handle_command(r#"{"command":"lease-acquire"}"#, 1)
            .contains(r#""ok":true"#));
        // A window that cannot be sampled receives no live input, by any of the three routes.
        for request in [
            r#"{"command":"actuate-manifest-action","slug":"mc","hwnd":1,"action_id":"MoveForward","dry_run":false}"#,
            r#"{"command":"leaf-execute-sequence","slug":"mc","hwnd":1,"actions":["MoveForward"],"dry_run":false}"#,
            r#"{"command":"actuate-relative-look","slug":"mc","hwnd":1,"dx":5,"pointer_locked":true,"foreground_verified":true,"dry_run":false}"#,
        ] {
            let out = host.handle_command(request, 2);
            assert!(out.contains("target-identity:"), "{out}");
        }
        // Escape or takeover blocks camera input too, including through steering.
        host.ll_hook_state()
            .hard_stop
            .store(true, std::sync::atomic::Ordering::Release);
        for request in [
            r#"{"command":"actuate-relative-look","hwnd":1,"dx":5,"pointer_locked":true,"foreground_verified":true,"dry_run":true}"#,
            r#"{"command":"steer-relative-look","hwnd":1,"angle_error_rad":0.1,"pointer_locked":true,"foreground_verified":true,"dry_run":true}"#,
        ] {
            let out = host.handle_command(request, 3);
            assert!(out.contains("ll-hook-takeover-or-hard-stop"), "{out}");
        }
    }

    #[test]
    fn onboarding_reports_an_audit_chain_that_refuses_the_record() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let mut host = RustJobDeckHost::open(tmp.path(), Some(games), None, 0).expect("host");
        let call = |host: &mut RustJobDeckHost, request: &str| -> serde_json::Value {
            serde_json::from_str(&host.handle_command(request, 1)).expect("json")
        };
        let start = r#"{"command":"onboard-start","slug":"minecraft"}"#;
        let healthy = call(&mut host, start);
        assert_eq!(healthy["ok"], true, "{healthy}");

        std::fs::write(tmp.path().join("onboard.audit.jsonl"), "not-a-record").unwrap();
        let stop = call(&mut host, r#"{"command":"onboard-stop"}"#);
        assert_eq!(stop["ok"], false, "{stop}");
        assert_eq!(stop["report"]["cleanup_verified"], true, "{stop}");
        assert!(stop["report"]["block_reason"]
            .to_string()
            .contains("audit append failed"));

        host.selected_workspace = None;
        let blocked = call(&mut host, start);
        assert_eq!(blocked["ok"], false, "{blocked}");
        assert!(blocked["report"]["block_reason"]
            .to_string()
            .contains("audit append failed"));
        assert_eq!(host.selected_workspace, None);
    }

    #[cfg(windows)]
    #[test]
    fn attached_ll_hooks_feed_the_hosts_own_latches() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 0).expect("host");
        let status = |host: &mut RustJobDeckHost| {
            parse_ll_hook_status_response(
                &host.handle_command(r#"{"command":"ll-hook-status"}"#, 1),
            )
            .expect("ll-hook-status")
        };
        assert!(!status(&mut host).hooks_attached);
        let guard = host.attach_ll_hooks().expect("install hooks");
        assert!(std::sync::Arc::ptr_eq(guard.state(), &host.ll_hook_state()));
        assert!(status(&mut host).hooks_attached);
        drop(guard);
        assert!(!status(&mut host).hooks_attached);
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn resident_vitals_expire_on_eval_clock_and_host_wall_clock_without_newer_frames() {
        use maelstrom_w101::fetch_quest_planner::{FetchQuestPermission, FetchQuestPlannerConfig};
        use maelstrom_w101::quest_intent::VerifiedQuestAllowlist;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;

        let dir = tempfile::tempdir().expect("tempdir");
        let games_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let host_clock = Arc::new(AtomicU64::new(100));
        let clock_clone = Arc::clone(&host_clock);
        let mut host = RustJobDeckHost::open(dir.path(), Some(games_dir), None, 0)
            .expect("open")
            .with_monotonic_clock(move || clock_clone.load(Ordering::Acquire));

        let mut call = |req: serde_json::Value, call_now_ms: u64| -> serde_json::Value {
            serde_json::from_str(&host.handle_command(&req.to_string(), call_now_ms))
                .expect("json reply")
        };

        assert_eq!(
            call(
                serde_json::json!({ "command": "adapter-select", "slug": "w101" }),
                0
            )["ok"],
            true
        );

        let mut cfg = FetchQuestPlannerConfig::observe_pinned(
            "build-sha-pinned",
            4242,
            9999,
            "corr-e010-wall-1",
            VerifiedQuestAllowlist {
                allow_mainline: true,
                ..VerifiedQuestAllowlist::default()
            },
        );
        cfg.permission = FetchQuestPermission::Play;

        // Ingest one frame with readable vitals at captured_ms=5_000 and host wall-clock=100ms.
        assert_eq!(
            call(
                serde_json::json!({
                    "command": "data-ingest-adapter-snapshot",
                    "merge_provider_slot": false,
                    "snapshot": {
                        "identity": {
                            "observation_id": "wall-1",
                            "game_id": "w101",
                            "provider_id": "recorded-journal",
                            "provider_present": true,
                            "target_pid": 4242,
                            "target_hwnd": 9999,
                            "captured_ms": 5_000
                        },
                        "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                        "observed_vitals": { "health_ratio": 0.92, "mana_ratio": 0.80 },
                        "tracked_quest": {
                            "quest_id": "quest-A",
                            "stage_id": "stage-1",
                            "quest_title": "Red Rosa",
                            "objective_text": "Talk To Merle Ambrose in The Commons",
                            "observed_ms": 5_000,
                            "quest_completed": false,
                            "source": "recorded-journal"
                        }
                    }
                }),
                0
            )["ok"],
            true
        );

        // 1. Fresh at now_ms=5_050 and wall-clock=5_100 (exactly at 5_000ms wall-clock boundary).
        host_clock.store(5_100, Ordering::Release);
        let fresh_plan = call(
            serde_json::json!({
                "command": "w101-fetch-quest-plan-step",
                "config": cfg,
                "reset_session": true,
                "use_resident_context": true,
                "now_ms": 5_050,
                "build_hash": "build-sha-pinned",
                "window_focused": true,
                "user_takeover_active": false,
                "is_mainline": true,
            }),
            0,
        );
        assert_eq!(
            fresh_plan["resident_context"]["vitals_recent"], true,
            "{fresh_plan}"
        );
        let env = fresh_plan["decision"]["ProposeEnvelope"]["envelope"].clone();
        let fresh_eval = call(
            serde_json::json!({
                "command": "fn-request-eval",
                "slug": "w101",
                "use_resident_context": true,
                "now_ms": 5_050,
                "envelope": env,
            }),
            0,
        );
        assert_eq!(
            fresh_eval["receipt"]["outcome"]["kind"], "resolved",
            "{fresh_eval}"
        );

        // 2. With NO newer frame arriving and wall-clock still <= 5_000ms, advancing eval now_ms past
        //    captured_ms + 5_000 (10_001) expires vitals on BOTH planner and executor.
        let eval_clock_stale_plan = call(
            serde_json::json!({
                "command": "w101-fetch-quest-plan-step",
                "config": cfg,
                "reset_session": true,
                "use_resident_context": true,
                "now_ms": 10_001,
                "build_hash": "build-sha-pinned",
                "window_focused": true,
                "user_takeover_active": false,
                "is_mainline": true,
            }),
            0,
        );
        assert_eq!(
            eval_clock_stale_plan["resident_context"]["vitals_recent"], false,
            "{eval_clock_stale_plan}"
        );
        assert_eq!(
            eval_clock_stale_plan["decision"]["Halted"], "UnreadVitals",
            "{eval_clock_stale_plan}"
        );

        let mut env_eval_stale = env.clone();
        env_eval_stale["idempotency_key"] = serde_json::json!("corr-e010-wall-1:eval-stale");
        let eval_clock_stale_exec = call(
            serde_json::json!({
                "command": "fn-request-eval",
                "slug": "w101",
                "use_resident_context": true,
                "now_ms": 10_001,
                "envelope": env_eval_stale,
            }),
            0,
        );
        assert_eq!(
            eval_clock_stale_exec["receipt"]["outcome"]["kind"], "rejected_precondition",
            "{eval_clock_stale_exec}"
        );

        // 3. Even when callers omit now_ms (0) and NO newer frame arrives, advancing the monotonic
        //    host wall-clock past 5_000ms (100 -> 5_101) expires vitals on BOTH planner and executor.
        host_clock.store(5_101, Ordering::Release);
        let wall_stale_plan = call(
            serde_json::json!({
                "command": "w101-fetch-quest-plan-step",
                "config": cfg,
                "reset_session": true,
                "use_resident_context": true,
                "now_ms": 5_050,
                "build_hash": "build-sha-pinned",
                "window_focused": true,
                "user_takeover_active": false,
                "is_mainline": true,
            }),
            0,
        );
        assert_eq!(
            wall_stale_plan["resident_context"]["vitals_recent"], false,
            "{wall_stale_plan}"
        );
        assert_eq!(
            wall_stale_plan["decision"]["Halted"], "UnreadVitals",
            "{wall_stale_plan}"
        );

        let mut env_wall_stale = env.clone();
        env_wall_stale["idempotency_key"] = serde_json::json!("corr-e010-wall-1:wall-stale");
        let wall_stale_exec = call(
            serde_json::json!({
                "command": "fn-request-eval",
                "slug": "w101",
                "use_resident_context": true,
                "envelope": env_wall_stale,
            }),
            0,
        );
        assert_eq!(
            wall_stale_exec["receipt"]["outcome"]["kind"], "rejected_precondition",
            "{wall_stale_exec}"
        );

        // 4. A frame carrying NO gauges must NOT refresh vitals_recorded_host_ms.
        assert_eq!(
            call(
                serde_json::json!({
                    "command": "data-ingest-adapter-snapshot",
                    "merge_provider_slot": false,
                    "snapshot": {
                        "identity": {
                            "observation_id": "wall-2-no-gauges",
                            "game_id": "w101",
                            "provider_id": "recorded-journal",
                            "provider_present": true,
                            "target_pid": 4242,
                            "target_hwnd": 9999,
                            "captured_ms": 5_100
                        },
                        "booleans": { "loading": false, "in_combat": false, "dialogue_open": false },
                        "tracked_quest": {
                            "quest_id": "quest-A",
                            "stage_id": "stage-1",
                            "quest_title": "Red Rosa",
                            "objective_text": "Talk To Merle Ambrose in The Commons",
                            "observed_ms": 5_100,
                            "quest_completed": false,
                            "source": "recorded-journal"
                        }
                    }
                }),
                0
            )["ok"],
            true
        );
        let mut env_after_no_gauge = env;
        env_after_no_gauge["idempotency_key"] =
            serde_json::json!("corr-e010-wall-1:after-no-gauge");
        let still_stale_exec = call(
            serde_json::json!({
                "command": "fn-request-eval",
                "slug": "w101",
                "use_resident_context": true,
                "envelope": env_after_no_gauge,
            }),
            0,
        );
        assert_eq!(
            still_stale_exec["receipt"]["outcome"]["kind"], "rejected_precondition",
            "{still_stale_exec}"
        );
    }

    #[test]
    fn host_restart_advances_operation_ids_and_bounded_tick_measures_real_timings_and_honest_multiview(
    ) {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;

        let dir = tempfile::tempdir().expect("tempdir");
        let games_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");

        // 1. First host process runs step-1 and tick-2 (with measured microsecond clock).
        {
            let us_clock = Arc::new(AtomicU64::new(1_000));
            let clock_steps = Arc::clone(&us_clock);
            let mut host = RustJobDeckHost::open(dir.path(), Some(games_dir.clone()), None, 10)
                .expect("open 1")
                .with_monotonic_clock_us(move || {
                    // Advance monotonically on each read: baseline=120 us, closed_loop=240 us.
                    clock_steps.fetch_add(120, Ordering::AcqRel)
                });
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(
                    &host.handle_command(r#"{"command":"adapter-select","slug":"w101"}"#, 11)
                )
                .unwrap()["ok"],
                true
            );
            let step1: serde_json::Value =
                serde_json::from_str(&host.handle_command(r#"{"command":"step"}"#, 12))
                    .expect("step1");
            assert_eq!(step1["ok"], true, "{step1}");
            assert_eq!(step1["operation_id"], "step-1");

            // Frame tick must NOT fabricate constant 500 us or self-agreeing `Confirmed` from 1 tick.
            let frame = vec![42u8; 64 * 64 * 4];
            let mut rois = std::collections::BTreeMap::new();
            rois.insert(
                "hud.hp_globe".to_string(),
                crate::adapter_sensors::SensorRoiRect {
                    x: 0,
                    y: 0,
                    width: 16,
                    height: 16,
                },
            );
            let tick2: serde_json::Value =
                serde_json::from_str(&host.run_bounded_tick(&rois, Some((&frame, 64, 64)), 13))
                    .expect("tick2");
            assert_eq!(tick2["ok"], true, "{tick2}");
            assert_eq!(tick2["operation_id"], "tick-2");
            assert_eq!(tick2["timings_measured"], true);
            assert_eq!(tick2["anytime_budget"]["elapsed_us"], 240);
            assert_ne!(tick2["anytime_budget"]["elapsed_us"], 1_000);
            assert!(
                tick2["multiview_verdict"].get("Unknown").is_some(),
                "single-tick frame must not falsely report Confirmed: {tick2}"
            );
        }

        // 2. Restarted host on the same data_root resumes strictly past tick-2 (step-3, tick-4)
        //    and leaves step-1's journal intact (3 entries: Queued, Running, Succeeded).
        {
            let mut host2 =
                RustJobDeckHost::open(dir.path(), Some(games_dir), None, 20).expect("reopen");
            let step3: serde_json::Value =
                serde_json::from_str(&host2.handle_command(r#"{"command":"step"}"#, 21))
                    .expect("step3");
            assert_eq!(step3["ok"], true, "{step3}");
            assert_eq!(step3["operation_id"], "step-3");

            let tick4: serde_json::Value = serde_json::from_str(&host2.run_bounded_tick(
                &std::collections::BTreeMap::new(),
                None,
                22,
            ))
            .expect("tick4");
            assert_eq!(tick4["ok"], true, "{tick4}");
            assert_eq!(tick4["operation_id"], "tick-4");
            assert_eq!(tick4["timings_measured"], false);
            assert_eq!(tick4["anytime_budget"]["elapsed_us"], 0);

            let j1 = host2.scheduler.read_journal("step-1").expect("journal 1");
            assert_eq!(
                j1.len(),
                3,
                "step-1 journal must not be appended on restart"
            );
        }
    }

    #[test]
    fn published_dispatch_authority_follows_latches_and_silent_lease_release() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(dir.path(), None, None, 1).expect("host");
        let lease = host.handle_command(r#"{"command":"lease-acquire","owner":"t"}"#, 2);
        assert!(lease.contains("\"ok\":true"), "{lease}");
        assert!(host.data_server.categorized.governance().may_dispatch);

        host.ll_hook_state
            .hard_stop
            .store(true, std::sync::atomic::Ordering::Release);
        host.sync_host_governance();
        let latched = host.data_server.categorized.governance().clone();
        assert_eq!(latched.dispatch_state, "Stopped");
        assert!(!latched.may_dispatch);

        host.ll_hook_state.reset_all();
        host.lease = None;
        host.sync_host_governance();
        let released = host.data_server.categorized.governance();
        assert_eq!(released.dispatch_state, "Observe");
        assert!(!released.may_dispatch);
    }

    #[test]
    fn tick_prompt_multiview_confirms_shared_prompt_and_fails_closed_on_conflict_skew_or_absence() {
        use maelstrom_core::data_service::{ContextDomainState, ObservationIdentity};
        use maelstrom_core::multiview_agreement::MultiViewVerdict;

        let mut ocr_readings = std::collections::BTreeMap::new();
        ocr_readings.insert(
            "hud.prompt_text".to_string(),
            crate::adapter_sensors::SensorFactValue::Text("  Press X to Talk  ".to_string()),
        );

        let make_ctx = |prompt: Option<&str>, present: bool, captured_ms: u64| ContextDomainState {
            active_ui_prompt: prompt.map(str::to_string),
            observation_identity: Some(ObservationIdentity {
                observation_id: "obs-ui-42".into(),
                game_id: "w101".into(),
                provider_id: "w101.ui_tree".into(),
                provider_present: present,
                target_pid: Some(1234),
                target_hwnd: Some(5678),
                captured_ms,
            }),
            ..ContextDomainState::default()
        };

        fn tree(ctx: &ContextDomainState) -> Option<(&str, &ObservationIdentity)> {
            ctx.active_ui_prompt
                .as_deref()
                .zip(ctx.observation_identity.as_ref())
        }

        // 1. Fresh matching OCR + present UiTree provider -> Confirmed.
        let confirmed = evaluate_tick_prompt_multiview(
            Some(&ocr_readings),
            Some(7),
            tree(&make_ctx(Some("Press X to Talk"), true, 1_100)),
            10,
            1_200,
        );
        assert_eq!(
            confirmed,
            MultiViewVerdict::Confirmed {
                value_label: "Press X to Talk".to_string(),
                agreeing_views: 2,
            }
        );

        // 2. Conflicting labels -> Unknown with both labels surfaced.
        let conflict = evaluate_tick_prompt_multiview(
            Some(&ocr_readings),
            Some(7),
            tree(&make_ctx(Some("Press X to Enter"), true, 1_100)),
            10,
            1_200,
        );
        match conflict {
            MultiViewVerdict::Unknown {
                distinct_labels, ..
            } => {
                assert_eq!(distinct_labels.len(), 2);
            }
            other => panic!("expected Unknown on conflict, got {other:?}"),
        }

        // 3. Stale UiTree capture skew (> 250 ms) -> Unknown.
        let stale = evaluate_tick_prompt_multiview(
            Some(&ocr_readings),
            Some(7),
            tree(&make_ctx(Some("Press X to Talk"), true, 900)),
            10,
            1_200,
        );
        assert!(
            matches!(stale, MultiViewVerdict::Unknown { .. }),
            "{stale:?}"
        );

        // 4. Provider absent (`provider_present == false`) -> fails closed as Unknown.
        let absent_provider = evaluate_tick_prompt_multiview(
            Some(&ocr_readings),
            Some(7),
            tree(&make_ctx(Some("Press X to Talk"), false, 1_150)),
            10,
            1_200,
        );
        assert!(
            matches!(absent_provider, MultiViewVerdict::Unknown { .. }),
            "{absent_provider:?}"
        );

        // 5. Single view only (missing frame / OCR) -> Unknown.
        let single_view = evaluate_tick_prompt_multiview(
            None,
            None,
            tree(&make_ctx(Some("Press X to Talk"), true, 1_150)),
            10,
            1_200,
        );
        assert!(
            matches!(single_view, MultiViewVerdict::Unknown { .. }),
            "{single_view:?}"
        );
    }

    #[test]
    fn host_status_and_reconciled_interrupted_surface_empty_and_damaged_journals() {
        let dir = tempfile::tempdir().expect("tempdir");

        // Pre-seed a crashed Running journal (step-1), an empty journal (step-2), and a torn journal (step-4).
        let op1 = dir.path().join("operations").join("step-1");
        std::fs::create_dir_all(&op1).expect("mkdir op1");
        std::fs::write(
            op1.join("journal.jsonl"),
            "{\"operation_id\":\"step-1\",\"kind\":\"deck.step\",\"state\":\"running\",\"timestamp_ms\":10,\"detail\":\"started\"}\n",
        )
        .expect("write op1");

        let op2 = dir.path().join("operations").join("step-2");
        std::fs::create_dir_all(&op2).expect("mkdir op2");
        std::fs::write(op2.join("journal.jsonl"), "").expect("write op2");

        let op4 = dir.path().join("operations").join("step-4");
        std::fs::create_dir_all(&op4).expect("mkdir op4");
        std::fs::write(
            op4.join("journal.jsonl"),
            "{\"operation_id\":\"step-4\",\"state\":",
        )
        .expect("write op4");

        let mut host = RustJobDeckHost::open(dir.path(), None, None, 500).expect("open host");

        let status: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"status"}"#, 501))
                .expect("status");
        assert_eq!(status["ok"], true);
        assert_eq!(status["steps_executed"], 4);
        assert_eq!(status["reconciled_interrupted_count"], 2);
        assert_eq!(status["damaged_journal_count"], 1);

        let rec: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"reconciled-interrupted"}"#, 502),
        )
        .expect("reconciled");
        assert_eq!(rec["ok"], true);
        assert_eq!(rec["interrupted"], serde_json::json!(["step-1", "step-2"]));
        assert_eq!(rec["damaged"].as_array().map(Vec::len), Some(1));
        assert_eq!(rec["damaged"][0]["operation_id"], "step-4");

        let next_step: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"step"}"#, 503)).expect("step");
        assert_eq!(next_step["ok"], true);
        assert_eq!(next_step["operation_id"], "step-5");
    }

    #[test]
    fn lost_pipe_reply_step_replay_and_lookup_request_preserve_single_operation() {
        let dir = tempfile::tempdir().expect("tempdir");

        // 1. Initial step with caller request_id executes once (`step-1`, `replayed: false`).
        {
            let mut host = RustJobDeckHost::open(dir.path(), None, None, 100).expect("open 1");
            let missing: serde_json::Value = serde_json::from_str(&host.handle_command(
                r#"{"command":"lookup-request","request_id":"lost-reply-1"}"#,
                101,
            ))
            .expect("lookup missing");
            assert_eq!(missing["ok"], true);
            assert_eq!(missing["found"], false);

            // Blank or non-string request_id fails closed without advancing step_counter.
            let bad_blank: serde_json::Value = serde_json::from_str(
                &host.handle_command(r#"{"command":"step","request_id":"   "}"#, 102),
            )
            .expect("bad blank");
            assert_eq!(bad_blank["ok"], false);
            let bad_type: serde_json::Value = serde_json::from_str(
                &host.handle_command(r#"{"command":"step","request_id":42}"#, 103),
            )
            .expect("bad type");
            assert_eq!(bad_type["ok"], false);

            let first: serde_json::Value = serde_json::from_str(
                &host.handle_command(r#"{"command":"step","request_id":"lost-reply-1"}"#, 104),
            )
            .expect("first step");
            assert_eq!(first["ok"], true, "{first}");
            assert_eq!(first["operation_id"], "step-1");
            assert_eq!(first["request_id"], "lost-reply-1");
            assert_eq!(first["replayed"], false);

            // Simulate caller retrying after a lost pipe reply: replays step-1 without creating step-2.
            let replay: serde_json::Value = serde_json::from_str(
                &host.handle_command(r#"{"command":"step","request_id":"lost-reply-1"}"#, 105),
            )
            .expect("replay step");
            assert_eq!(replay["ok"], true, "{replay}");
            assert_eq!(replay["operation_id"], "step-1");
            assert_eq!(replay["request_id"], "lost-reply-1");
            assert_eq!(replay["state"], "succeeded");
            assert_eq!(replay["replayed"], true);

            assert!(
                !dir.path()
                    .join("operations")
                    .join("step-2")
                    .join("journal.jsonl")
                    .exists(),
                "replayed request_id must not create step-2"
            );
            assert_eq!(host.scheduler.read_journal("step-1").unwrap().len(), 3);
        }

        // 2. Across restart, lookup-request and replay still resolve to step-1 and never lift pause.
        {
            let mut host2 = RustJobDeckHost::open(dir.path(), None, None, 200).expect("open 2");
            let found: serde_json::Value = serde_json::from_str(&host2.handle_command(
                r#"{"command":"lookup-request","request_id":"lost-reply-1"}"#,
                201,
            ))
            .expect("lookup after restart");
            assert_eq!(found["ok"], true, "{found}");
            assert_eq!(found["found"], true);
            assert_eq!(found["reconciliation_required"], false);
            assert_eq!(found["operation_id"], "step-1");
            assert_eq!(found["state"], "succeeded");

            let replay_after_restart: serde_json::Value = serde_json::from_str(
                &host2.handle_command(r#"{"command":"step","request_id":"lost-reply-1"}"#, 202),
            )
            .expect("replay after restart");
            assert_eq!(replay_after_restart["ok"], true);
            assert_eq!(replay_after_restart["operation_id"], "step-1");
            assert_eq!(replay_after_restart["replayed"], true);
            assert_eq!(host2.scheduler.read_journal("step-1").unwrap().len(), 3);

            // Pause latch still blocks replayed step requests (never lifts pause).
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(
                    &host2.handle_command(r#"{"command":"pause"}"#, 203)
                )
                .unwrap()["ok"],
                true
            );
            let paused_replay: serde_json::Value = serde_json::from_str(
                &host2.handle_command(r#"{"command":"step","request_id":"lost-reply-1"}"#, 204),
            )
            .expect("paused replay");
            assert_eq!(paused_replay["ok"], false);
            assert_eq!(paused_replay["error"], "host-paused-or-stopped");
        }
    }

    #[test]
    fn bridge_wire_envelope_versions_read_only_commands_and_projects_observed_facts_fail_closed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(dir.path(), None, None, 100).expect("open host");

        // 1. All 4 read-only bridge commands + unknown command carry `schemaVersion: 1` and
        //    preserve legacy top-level keys alongside `result`.
        for (cmd, legacy_key) in [
            ("capabilities", "commands"),
            ("catalog", "cards"),
            ("state", "mode"),
            ("snapshot", "snapshot"),
        ] {
            let reply: serde_json::Value = serde_json::from_str(&host.handle_command(
                &serde_json::json!({"command": cmd, "arguments": {}}).to_string(),
                101,
            ))
            .expect("parse reply");
            assert_eq!(reply["schemaVersion"], 1, "{cmd}: {reply}");
            assert_eq!(reply["ok"], true, "{cmd}: {reply}");
            assert!(reply["error"].is_null(), "{cmd}: {reply}");
            assert!(reply["result"].is_object(), "{cmd}: {reply}");
            assert!(reply.get(legacy_key).is_some(), "{cmd}: {reply}");
        }

        let unknown: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"no-such-bridge-cmd"}"#, 102))
                .expect("parse unknown");
        assert_eq!(unknown["schemaVersion"], 1, "{unknown}");
        assert_eq!(unknown["ok"], false, "{unknown}");

        // 2. Fresh host snapshot fails closed: disconnected, null facts, empty aliases, no boot
        //    defaults (`Unknown` zone or `in_combat=false`) leaked into aliases.
        let idle_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 103),
        )
        .expect("idle snapshot");
        assert_eq!(idle_snap["result"]["connected"], false, "{idle_snap}");
        assert!(idle_snap["result"]["facts"].is_null(), "{idle_snap}");
        assert_eq!(
            idle_snap["result"]["aliases"].as_array().unwrap().len(),
            0,
            "{idle_snap}"
        );
        let unavail = idle_snap["result"]["unavailable"].as_array().unwrap();
        assert!(unavail.iter().any(|v| v == "zone.name"));
        assert!(unavail.iter().any(|v| v == "combat.active"));
        assert!(unavail.iter().any(|v| v == "position.x"));

        // 3. Unattributed observation (no target_hwnd and no target_pid) never projects aliases.
        let unattributed = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "snapshot": {
                    "identity": {
                        "observation_id": "unattr-1",
                        "game_id": "wizard101",
                        "provider_id": "test-probe",
                        "provider_present": true,
                        "captured_ms": 1_796_343_765_561u64
                    },
                    "zone": "WizardCity/WC_Hub",
                    "booleans": { "in_combat": true }
                }
            })
            .to_string(),
            104,
        );
        assert!(unattributed.contains(r#""ok":true"#), "{unattributed}");
        let unattr_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 105),
        )
        .expect("unattributed snapshot");
        assert_eq!(unattr_snap["result"]["connected"], false, "{unattr_snap}");
        assert!(unattr_snap["result"]["facts"].is_null(), "{unattr_snap}");
        assert_eq!(
            unattr_snap["result"]["aliases"].as_array().unwrap().len(),
            0
        );

        // 4. Target-attributed live observation projects exact typed aliases and RFC-3339 UTC.
        let captured_ms: u64 = 1_796_343_765_561; // 2026-12-04T00:22:45.561Z
        let expected_utc = format_epoch_ms_rfc3339_utc(captured_ms).expect("valid utc");
        assert_eq!(expected_utc.len(), 24);
        assert!(expected_utc.ends_with('Z'));

        let live_ingest = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "snapshot": {
                    "identity": {
                        "observation_id": "obs-live-1",
                        "game_id": "wizard101",
                        "provider_id": "w101-probe",
                        "provider_present": true,
                        "target_pid": 9001,
                        "target_hwnd": 4096,
                        "captured_ms": captured_ms
                    },
                    "zone": "WizardCity/WC_Hub",
                    "position": [12.5, -4.25, 100.0],
                    "booleans": { "in_combat": true }
                }
            })
            .to_string(),
            106,
        );
        assert!(live_ingest.contains(r#""ok":true"#), "{live_ingest}");

        let live_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 107),
        )
        .expect("live snapshot");
        assert_eq!(live_snap["schemaVersion"], 1);
        assert_eq!(live_snap["result"]["connected"], true, "{live_snap}");
        assert_eq!(
            live_snap["result"]["facts"]["targetId"],
            "hwnd:4096:pid:9001"
        );
        assert_eq!(live_snap["result"]["facts"]["source"], "w101-probe");
        assert_eq!(live_snap["result"]["facts"]["observedUtc"], expected_utc);
        assert_eq!(live_snap["result"]["facts"]["gameId"], "wizard101");

        let aliases = live_snap["result"]["aliases"].as_array().unwrap();
        assert_eq!(aliases.len(), 5, "{live_snap}");
        let find_alias = |id: &str| {
            aliases
                .iter()
                .find(|a| a["id"] == id)
                .unwrap_or_else(|| panic!("missing alias {id} in {live_snap}"))
        };
        assert_eq!(find_alias("zone.name")["dataType"], "STRING");
        assert_eq!(find_alias("zone.name")["value"], "WizardCity/WC_Hub");
        assert_eq!(find_alias("combat.active")["dataType"], "BOOL");
        assert_eq!(find_alias("combat.active")["value"], true);
        assert_eq!(find_alias("position.x")["dataType"], "REAL");
        assert_eq!(find_alias("position.x")["value"], 12.5);
        assert_eq!(find_alias("position.y")["value"], -4.25);
        assert_eq!(find_alias("position.z")["value"], 100.0);

        let live_unavail = live_snap["result"]["unavailable"].as_array().unwrap();
        assert!(!live_unavail.iter().any(|v| v == "zone.name"));
        assert!(!live_unavail.iter().any(|v| v == "combat.active"));
        assert!(live_unavail.iter().any(|v| v == "health"));
        assert!(live_unavail.iter().any(|v| v == "nativeIdle"));

        // 4b. A newer prompt-only sibling provider patch (`merge_provider_slot: true`) must NOT
        //     launder the earlier provider's `zone`/`combat`/`position` under a newer `observedUtc`
        //     or overwrite its `source`.
        let prompt_patch = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "sensor-prompt-1",
                        "game_id": "wizard101",
                        "provider_id": "sensor:cached-frame",
                        "provider_present": true,
                        "target_pid": 9001,
                        "target_hwnd": 4096,
                        "captured_ms": captured_ms + 4_000
                    },
                    "active_ui_prompt": "Press X to Talk"
                }
            })
            .to_string(),
            107,
        );
        assert!(prompt_patch.contains(r#""ok":true"#), "{prompt_patch}");
        let after_patch: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 107),
        )
        .expect("snapshot after prompt patch");
        assert_eq!(
            after_patch["result"]["facts"]["observedUtc"], expected_utc,
            "prompt-only sibling patch must not launder zone/combat/position timestamp: {after_patch}"
        );
        assert_eq!(after_patch["result"]["facts"]["source"], "w101-probe");

        // 5. Foreign window connect clears prior window facts so they never leak across targets.
        let connect_other = host.handle_command(r#"{"command":"connect","hwnd":9999}"#, 108);
        assert!(connect_other.contains(r#""ok":true"#), "{connect_other}");
        let other_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 109),
        )
        .expect("other window snapshot");
        assert_eq!(other_snap["result"]["connected"], true);
        assert!(other_snap["result"]["facts"].is_null(), "{other_snap}");
        assert_eq!(other_snap["result"]["aliases"].as_array().unwrap().len(), 0);

        // 6. Foreign-window observation ingested while connected to hwnd 9999 is refused.
        let foreign_ingest = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "snapshot": {
                    "identity": {
                        "observation_id": "obs-foreign-1",
                        "game_id": "wizard101",
                        "provider_id": "w101-probe",
                        "provider_present": true,
                        "target_pid": 9001,
                        "target_hwnd": 4096,
                        "captured_ms": captured_ms + 5_000
                    },
                    "zone": "ForeignZone"
                }
            })
            .to_string(),
            110,
        );
        assert!(foreign_ingest.contains(r#""ok":true"#), "{foreign_ingest}");
        let foreign_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 111),
        )
        .expect("foreign snapshot");
        assert!(foreign_snap["result"]["facts"].is_null(), "{foreign_snap}");
        assert_eq!(
            foreign_snap["result"]["aliases"].as_array().unwrap().len(),
            0
        );

        // 7. Absent provider and disconnect withdraw facts cleanly.
        let _ = host.handle_command(r#"{"command":"connect","hwnd":4096}"#, 112);
        let live2_ingest = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "snapshot": {
                    "identity": {
                        "observation_id": "obs-live-2",
                        "game_id": "wizard101",
                        "provider_id": "w101-probe",
                        "provider_present": true,
                        "target_pid": 9001,
                        "target_hwnd": 4096,
                        "captured_ms": captured_ms + 6_000
                    },
                    "zone": "WizardCity/WC_Commons"
                }
            })
            .to_string(),
            113,
        );
        assert!(live2_ingest.contains(r#""ok":true"#), "{live2_ingest}");
        let match_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 114),
        )
        .expect("matching snapshot");
        assert_eq!(
            match_snap["result"]["aliases"].as_array().unwrap().len(),
            1,
            "unobserved combat_active/position must stay absent: {match_snap}"
        );
        assert_eq!(
            match_snap["result"]["aliases"][0]["value"],
            "WizardCity/WC_Commons"
        );

        let _ = host.handle_command(r#"{"command":"disconnect"}"#, 115);
        let disc_snap: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 116),
        )
        .expect("disconnected snapshot");
        assert_eq!(disc_snap["result"]["connected"], false, "{disc_snap}");
        assert!(disc_snap["result"]["facts"].is_null(), "{disc_snap}");
        assert_eq!(disc_snap["result"]["aliases"].as_array().unwrap().len(), 0);
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn golden_compat_maelstrom_fallback_bridge_decodes_rust_resident_replies() {
        use maelstrom_fallback::maelstrom_bridge::{BridgeReply, NativeHostState};
        use std::time::{Duration, UNIX_EPOCH};

        let dir = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(dir.path(), None, None, 100).expect("open host");

        // All 4 read-only commands must deserialize directly into `BridgeReply` with schemaVersion=1.
        for cmd in ["capabilities", "catalog", "state", "snapshot"] {
            let raw = host.handle_command(
                &serde_json::json!({"command": cmd, "arguments": {}}).to_string(),
                101,
            );
            let reply: BridgeReply = serde_json::from_str(&raw)
                .unwrap_or_else(|e| panic!("BridgeReply parse failed for {cmd}: {e}; raw={raw}"));
            assert_eq!(reply.schema_version, Some(1), "{cmd}");
            assert!(reply.ok, "{cmd}");
            assert!(reply.result.is_some(), "{cmd}");
        }

        // Ingest a live observed snapshot and verify `NativeHostState::from_snapshot_json_at`
        // projects exact typed facts when fresh and rejects them once stale (> 2s).
        let captured_ms: u64 = 1_796_343_765_561;
        let _ = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "snapshot": {
                    "identity": {
                        "observation_id": "golden-1",
                        "game_id": "wizard101",
                        "provider_id": "w101-probe",
                        "provider_present": true,
                        "target_pid": 7777,
                        "target_hwnd": 8888,
                        "captured_ms": captured_ms
                    },
                    "zone": "WizardCity/WC_Hub",
                    "position": [12.5, -4.25, 100.0],
                    "booleans": { "in_combat": true }
                }
            })
            .to_string(),
            102,
        );

        // With a wall clock, the host itself withholds an old or future-stamped observation.
        for (wall_ms, expected) in [
            (captured_ms + 500, 5),
            (captured_ms + 5_000, 0),
            (captured_ms - 1, 0),
        ] {
            host = host.with_wall_clock(move || wall_ms);
            let raw = host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 103);
            let reply: serde_json::Value = serde_json::from_str(&raw).expect("snapshot");
            let aliases = reply["result"]["aliases"].as_array().expect("aliases");
            assert_eq!(aliases.len(), expected, "{raw}");
            assert_eq!(reply["result"]["connected"], expected > 0, "{raw}");
        }
        host = host.with_wall_clock(move || captured_ms + 500);

        let snap_raw = host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 103);
        let snap_reply: BridgeReply = serde_json::from_str(&snap_raw).expect("BridgeReply");
        assert_eq!(snap_reply.schema_version, Some(1));
        assert!(snap_reply.ok);
        let result = snap_reply.result.as_ref().expect("snapshot result");

        let fresh_now = UNIX_EPOCH + Duration::from_millis(captured_ms + 500);
        let state = NativeHostState::from_snapshot_json_at(result, fresh_now);
        assert!(state.connected);
        assert!(state.observation_is_fresh(fresh_now));
        assert_eq!(state.game_id.as_deref(), Some("wizard101"));
        assert_eq!(state.target_id.as_deref(), Some("hwnd:8888:pid:7777"));
        assert_eq!(state.source.as_deref(), Some("w101-probe"));
        assert_eq!(state.zone_name.as_deref(), Some("WizardCity/WC_Hub"));
        assert_eq!(state.combat_active, Some(true));
        assert_eq!(state.position, Some([12.5, -4.25, 100.0]));
        assert_eq!(state.health_current, None);
        assert_eq!(state.native_idle, None);

        // Stale timestamp (> 2s) drops every projected alias fail-closed.
        let stale_now = UNIX_EPOCH + Duration::from_millis(captured_ms + 5_000);
        let stale_state = NativeHostState::from_snapshot_json_at(result, stale_now);
        assert!(stale_state.connected);
        assert!(!stale_state.observation_is_fresh(stale_now));
        assert_eq!(stale_state.zone_name, None);
        assert_eq!(stale_state.combat_active, None);
        assert_eq!(stale_state.position, None);
    }

    #[test]
    fn onboard_into_another_workspace_ends_the_old_session_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let mut host =
            RustJobDeckHost::open(dir.path(), Some(games), None, 100).expect("open host");
        let mut call = |request: serde_json::Value| -> serde_json::Value {
            serde_json::from_str(&host.handle_command(&request.to_string(), 101)).expect("json")
        };
        let onboard = |slug: &str, mode: &str| {
            serde_json::json!({
                "command": "onboard-start", "slug": slug, "mode": mode, "profile": "dry_run"
            })
        };
        let lease = serde_json::json!({ "command": "lease-status" });
        let deck = serde_json::json!({ "command": "deck-remove", "card": "absent" });

        assert_eq!(
            call(serde_json::json!({ "command": "adapter-select", "slug": "w101" }))["ok"],
            true
        );
        assert_eq!(
            call(serde_json::json!({ "command": "lease-acquire" }))["ok"],
            true
        );
        call(serde_json::json!({ "command": "deck-add", "card": "old-card" }));

        // The w101 lease cannot authorize Play in another workspace, and a refusal changes nothing.
        let play = call(onboard("minecraft", "Play"));
        assert_eq!(play["ok"], false, "{play}");
        assert!(
            play["report"]["block_reason"]
                .as_str()
                .unwrap_or_default()
                .contains("OsGameInputLease"),
            "{play}"
        );
        assert_eq!(play["report"]["cleanup_verified"], false, "{play}");
        assert_eq!(call(lease.clone())["held"], true);
        assert_eq!(call(deck.clone())["cards"], serde_json::json!(["old-card"]));

        // Unconfirmed cleanup refuses the change.
        let notice = dir.path().join("input-recovery-required.txt");
        std::fs::write(&notice, "test").expect("notice");
        let refused = call(onboard("minecraft", "Observe"));
        assert_eq!(refused["ok"], false, "{refused}");
        std::fs::remove_file(&notice).expect("clear notice");

        let moved = call(onboard("minecraft", "Observe"));
        assert_eq!(moved["ok"], true, "{moved}");
        assert_eq!(moved["report"]["cleanup_verified"], true, "{moved}");
        assert_eq!(call(lease)["held"], false);
        assert_eq!(call(deck)["cards"], serde_json::json!([]));
        let knowledge = call(serde_json::json!({ "command": "data-knowledge-summary" }));
        assert!(!knowledge.to_string().contains(r#""w101""#), "{knowledge}");
    }

    #[test]
    fn switching_workspace_ends_the_old_session_and_refuses_without_confirmed_cleanup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let base_ms: u64 = 1_796_346_793_000;
        let mut host = RustJobDeckHost::open(dir.path(), Some(games), None, 100)
            .expect("open host")
            .with_wall_clock(move || base_ms + 800);
        let mut call = |request: serde_json::Value| -> serde_json::Value {
            serde_json::from_str(&host.handle_command(&request.to_string(), 101)).expect("json")
        };
        let select = |slug: &str| serde_json::json!({ "command": "adapter-select", "slug": slug });
        let lease = serde_json::json!({ "command": "lease-status" });
        let snapshot = serde_json::json!({ "command": "snapshot", "arguments": {} });

        assert_eq!(call(select("w101"))["ok"], true);
        assert_eq!(
            call(serde_json::json!({ "command": "lease-acquire" }))["ok"],
            true
        );
        assert_eq!(
            call(serde_json::json!({ "command": "deck-add", "card": "old-card" }))["ok"],
            true
        );
        let ingested = call(serde_json::json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "observation_id": "a-1",
                    "game_id": "wizard101",
                    "provider_id": "probe-a",
                    "provider_present": true,
                    "target_pid": 1001,
                    "target_hwnd": 4096,
                    "captured_ms": base_ms
                },
                "zone": "WizardCity/WC_Hub",
                "booleans": { "in_combat": true },
                "observed_vitals": { "health_ratio": 0.5 }
            }
        }));
        assert_eq!(ingested["ok"], true, "{ingested}");
        assert!(!call(snapshot.clone())["result"]["facts"].is_null());

        // Reselecting the same workspace and a rejected selection keep the session.
        assert_eq!(call(select("w101"))["ok"], true);
        assert_eq!(call(select("no-such-workspace"))["ok"], false);
        assert_eq!(call(lease.clone())["held"], true);

        // A to B and back: nothing from the first A session survives.
        for slug in ["dodge", "w101"] {
            let switched = call(select(slug));
            assert_eq!(switched["ok"], true, "{switched}");
            assert_eq!(call(lease.clone())["held"], false);
            let facts = call(snapshot.clone());
            assert!(facts["result"]["facts"].is_null(), "{facts}");
            let deck = call(serde_json::json!({ "command": "deck-remove", "card": "absent" }));
            assert_eq!(deck["cards"], serde_json::json!([]));
        }
        let deck = call(serde_json::json!({ "command": "deck-add", "card": "new-card" }));
        assert_eq!(deck["cards"], serde_json::json!(["new-card"]));

        // An unconfirmed cleanup keeps the old selection.
        std::fs::write(dir.path().join("input-recovery-required.txt"), "test").expect("notice");
        let refused = call(select("dodge"));
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(refused["error"]
            .as_str()
            .unwrap_or_default()
            .contains("input recovery required"));
        let status = call(serde_json::json!({ "command": "status" }));
        assert!(status.to_string().contains(r#""w101""#), "{status}");
        assert!(!status.to_string().contains(r#""dodge""#), "{status}");
        let vitals = &host.data_server.categorized.resources().observed_vitals;
        assert_eq!(vitals.health_ratio, None, "old vitals survived the switch");
    }

    #[test]
    fn mixed_target_vitals_only_patch_invalidates_bridge_facts_while_same_target_preserves_them() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base_ms: u64 = 1_796_346_793_000;
        let mut host = RustJobDeckHost::open(dir.path(), None, None, 100)
            .expect("open host")
            .with_wall_clock(move || base_ms + 800);

        // 1. Target A publishes zone + combat + position.
        let ing_a = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "snapshot": {
                    "identity": {
                        "observation_id": "target-a-1",
                        "game_id": "wizard101",
                        "provider_id": "probe-a",
                        "provider_present": true,
                        "target_pid": 1001,
                        "target_hwnd": 4096,
                        "captured_ms": base_ms
                    },
                    "zone": "WizardCity/WC_Hub",
                    "position": [1.0, 2.0, 3.0],
                    "booleans": { "in_combat": true }
                }
            })
            .to_string(),
            101,
        );
        assert!(ing_a.contains(r#""ok":true"#), "{ing_a}");
        let expected_utc_a = format_epoch_ms_rfc3339_utc(base_ms).expect("utc");

        // 2. Control 1 (same-target vitals-only merge patch): legitimate Target A facts remain
        //    projected with Target A's original `observedUtc` and `source` (no timestamp laundering).
        let same_target_vitals = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "vitals-a-1",
                        "game_id": "wizard101",
                        "provider_id": "hud-vitals",
                        "provider_present": true,
                        "target_pid": 1001,
                        "target_hwnd": 4096,
                        "captured_ms": base_ms + 200
                    },
                    "observed_vitals": { "health_ratio": 0.75, "mana_ratio": 0.5 }
                }
            })
            .to_string(),
            102,
        );
        assert!(
            same_target_vitals.contains(r#""ok":true"#),
            "{same_target_vitals}"
        );
        let snap_same: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 103),
        )
        .expect("snap same target");
        assert_eq!(snap_same["result"]["connected"], true, "{snap_same}");
        assert_eq!(
            snap_same["result"]["facts"]["targetId"],
            "hwnd:4096:pid:1001"
        );
        assert_eq!(snap_same["result"]["facts"]["source"], "probe-a");
        assert_eq!(snap_same["result"]["facts"]["observedUtc"], expected_utc_a);
        assert_eq!(snap_same["result"]["aliases"].as_array().unwrap().len(), 5);

        // 3. Control 2 (same-target conflicting provider with bridge fact): replaces prior
        //    provider's aliases cleanly without mixing `probe-a` zone and `probe-b` combat.
        let same_target_conflict = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "conflict-a-2",
                        "game_id": "wizard101",
                        "provider_id": "probe-conflict",
                        "provider_present": true,
                        "target_pid": 1001,
                        "target_hwnd": 4096,
                        "captured_ms": base_ms + 300
                    },
                    "booleans": { "in_combat": false }
                }
            })
            .to_string(),
            104,
        );
        assert!(
            same_target_conflict.contains(r#""ok":true"#),
            "{same_target_conflict}"
        );
        let snap_conflict: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 105),
        )
        .expect("snap conflict");
        assert_eq!(snap_conflict["result"]["facts"]["source"], "probe-conflict");
        let conflict_aliases = snap_conflict["result"]["aliases"].as_array().unwrap();
        assert_eq!(conflict_aliases.len(), 1, "{snap_conflict}");
        assert_eq!(conflict_aliases[0]["id"], "combat.active");
        assert_eq!(conflict_aliases[0]["value"], false);

        // 4. MIXED-TARGET-CONTEXT: Target B sends a vitals-only merge patch -> MUST invalidate
        //    Target A's cached combat alias and identity immediately (`facts: null`, `aliases: []`).
        let target_b_vitals = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "vitals-b-1",
                        "game_id": "wizard101",
                        "provider_id": "hud-vitals",
                        "provider_present": true,
                        "target_pid": 2002,
                        "target_hwnd": 8192,
                        "captured_ms": base_ms + 400
                    },
                    "observed_vitals": { "health_ratio": 0.9, "mana_ratio": 0.8 }
                }
            })
            .to_string(),
            106,
        );
        assert!(
            target_b_vitals.contains(r#""ok":true"#),
            "{target_b_vitals}"
        );
        let snap_mixed: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 107),
        )
        .expect("snap mixed target");
        assert_eq!(snap_mixed["result"]["connected"], false, "{snap_mixed}");
        assert!(
            snap_mixed["result"]["facts"].is_null(),
            "Target B vitals-only patch must clear Target A facts: {snap_mixed}"
        );
        assert_eq!(
            snap_mixed["result"]["aliases"].as_array().unwrap().len(),
            0,
            "Target B vitals-only patch must clear Target A aliases: {snap_mixed}"
        );

        // 5. Once Target B supplies a zone, Target B's own fact projects cleanly.
        let target_b_zone = host.handle_command(
            &serde_json::json!({
                "command": "data-ingest-adapter-snapshot",
                "merge_provider_slot": true,
                "snapshot": {
                    "identity": {
                        "observation_id": "zone-b-1",
                        "game_id": "wizard101",
                        "provider_id": "probe-b",
                        "provider_present": true,
                        "target_pid": 2002,
                        "target_hwnd": 8192,
                        "captured_ms": base_ms + 500
                    },
                    "zone": "Krokotopia/KT_Hub"
                }
            })
            .to_string(),
            108,
        );
        assert!(target_b_zone.contains(r#""ok":true"#), "{target_b_zone}");
        let snap_b: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"snapshot","arguments":{}}"#, 109),
        )
        .expect("snap target b");
        assert_eq!(snap_b["result"]["connected"], true, "{snap_b}");
        assert_eq!(snap_b["result"]["facts"]["targetId"], "hwnd:8192:pid:2002");
        let b_aliases = snap_b["result"]["aliases"].as_array().unwrap();
        assert_eq!(b_aliases.len(), 1, "{snap_b}");
        assert_eq!(b_aliases[0]["id"], "zone.name");
        assert_eq!(b_aliases[0]["value"], "Krokotopia/KT_Hub");
    }

    /// A session hold keeps the game with one owner across its per-batch releases: another
    /// client of the same host and another host are both refused (the other host is told
    /// who holds it); the owner resumes without a gap; ending the session or letting it
    /// lapse frees the game.
    #[cfg(windows)]
    #[test]
    fn a_session_hold_keeps_the_game_across_batches_until_it_ends() {
        let local_app_data = tempfile::tempdir().expect("local_app_data");
        let dir_a = tempfile::tempdir().expect("dir_a");
        let dir_b = tempfile::tempdir().expect("dir_b");
        let mut a = RustJobDeckHost::open(dir_a.path(), None, None, 10)
            .expect("host_a")
            .with_local_app_data(local_app_data.path().to_path_buf());
        let mut b = RustJobDeckHost::open(dir_b.path(), None, None, 10)
            .expect("host_b")
            .with_local_app_data(local_app_data.path().to_path_buf());
        let call = |h: &mut RustJobDeckHost, req: &str, now: u64| -> serde_json::Value {
            serde_json::from_str(&h.handle_command(req, now)).expect("json")
        };
        let acq = r#"{"command":"lease-acquire","owner":"claude","session_ms":1000}"#;
        assert_eq!(call(&mut a, acq, 100)["ok"], true);
        let rel = call(&mut a, r#"{"command":"lease-release"}"#, 200);
        assert_eq!(rel["held_for_session"], true, "{rel}");
        // Between batches: nothing may dispatch here, and nobody else gets the game.
        assert_eq!(
            call(&mut a, r#"{"command":"lease-status"}"#, 210)["held"],
            false
        );
        let other = call(
            &mut a,
            r#"{"command":"lease-acquire","owner":"codex"}"#,
            220,
        );
        assert_eq!(other["error"], "input-held-for-session", "{other}");
        assert_eq!(other["holder"], "claude");
        let far = call(
            &mut b,
            r#"{"command":"lease-acquire","owner":"codex"}"#,
            230,
        );
        assert_eq!(far["ok"], false, "{far}");
        assert!(
            far["error"]
                .as_str()
                .unwrap_or("")
                .contains("held by claude"),
            "{far}"
        );
        // The owner's next batch resumes the parked lease.
        let again = call(
            &mut a,
            r#"{"command":"lease-acquire","owner":"claude"}"#,
            300,
        );
        assert_eq!(again["resumed_session"], true, "{again}");
        call(&mut a, r#"{"command":"lease-release"}"#, 400);
        // Lapsed at 1100: the next lease command frees the game.
        call(&mut a, r#"{"command":"lease-release"}"#, 1200);
        let now_free = call(
            &mut b,
            r#"{"command":"lease-acquire","owner":"codex"}"#,
            1300,
        );
        assert_eq!(now_free["ok"], true, "{now_free}");
        call(&mut b, r#"{"command":"lease-release"}"#, 1400);
        // An explicit end frees it at once.
        assert_eq!(call(&mut a, acq, 1500)["ok"], true);
        call(&mut a, r#"{"command":"lease-release"}"#, 1600);
        call(
            &mut a,
            r#"{"command":"lease-release","end_session":true}"#,
            1700,
        );
        assert_eq!(
            call(
                &mut b,
                r#"{"command":"lease-acquire","owner":"codex"}"#,
                1800
            )["ok"],
            true
        );
    }

    #[cfg(windows)]
    #[test]
    fn shared_user_lease_blocks_cross_data_dir_hosts_and_detects_user_recovery_notice() {
        let local_app_data = tempfile::tempdir().expect("local_app_data");
        let dir_a = tempfile::tempdir().expect("dir_a");
        let dir_b = tempfile::tempdir().expect("dir_b");

        let mut host_a = RustJobDeckHost::open(dir_a.path(), None, None, 10)
            .expect("host_a")
            .with_local_app_data(local_app_data.path().to_path_buf());
        let mut host_b = RustJobDeckHost::open(dir_b.path(), None, None, 10)
            .expect("host_b")
            .with_local_app_data(local_app_data.path().to_path_buf());

        let acq_a: serde_json::Value = serde_json::from_str(
            &host_a.handle_command(r#"{"command":"lease-acquire","owner":"host-a"}"#, 11),
        )
        .expect("acq_a");
        assert_eq!(acq_a["ok"], true, "{acq_a}");
        assert_eq!(acq_a["shared_user_lease"], true, "{acq_a}");

        // Second host with a completely different data_root must be blocked by the shared per-user lock.
        let acq_b: serde_json::Value = serde_json::from_str(
            &host_b.handle_command(r#"{"command":"lease-acquire","owner":"host-b"}"#, 12),
        )
        .expect("acq_b");
        assert_eq!(acq_b["ok"], false, "{acq_b}");

        let rel_a: serde_json::Value =
            serde_json::from_str(&host_a.handle_command(r#"{"command":"lease-release"}"#, 13))
                .expect("rel_a");
        assert_eq!(rel_a["ok"], true, "{rel_a}");

        // Recovery notice inside the shared per-user lease folder must trip lease-status & cleanup-verify.
        let shared_dir = crate::user_input_lease::user_lease_dir(local_app_data.path());
        std::fs::write(shared_dir.join("input-recovery-required.txt"), b"held")
            .expect("write recovery notice");
        let status_b: serde_json::Value =
            serde_json::from_str(&host_b.handle_command(r#"{"command":"lease-status"}"#, 14))
                .expect("status_b");
        assert_eq!(status_b["recovery_required"], true, "{status_b}");
        let cleanup_b: serde_json::Value =
            serde_json::from_str(&host_b.handle_command(r#"{"command":"cleanup-verify"}"#, 15))
                .expect("cleanup_b");
        assert_eq!(cleanup_b["ok"], false, "{cleanup_b}");
        assert_eq!(cleanup_b["recovery_required"], true, "{cleanup_b}");
    }

    /// The loop's target tracker sees what the selected pack's declared perception sees: with
    /// the Minecraft pack (which declares the superflat creature source) a pink creature on a
    /// sky-over-grass frame becomes a confirmed primary target where it is drawn; with no pack
    /// selected the same frame tracks nothing.
    #[test]
    fn the_tick_keeps_the_pack_skeleton_and_projects_it_into_tags() {
        use crate::adapter_sensors::SensorFactValue;
        let games = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let data = tempfile::tempdir().expect("data");
        let mut host =
            RustJobDeckHost::open(data.path(), Some(games), None, 100).expect("open host");
        let health = maelstrom_core::native_lexicon::skeleton_tag_name(
            "/ui/hud/health",
            "obs.vital.health_ratio",
        );

        // No pack: no skeleton, no skeleton tags.
        assert!(host.step_skeleton(None, 1_000).is_none());

        for slug in ["minecraft", "w101"] {
            let sel: serde_json::Value = serde_json::from_str(&host.handle_command(
                &format!(r#"{{"command":"adapter-select","slug":"{slug}"}}"#),
                101,
            ))
            .expect("select");
            assert_eq!(sel["ok"], true, "{sel}");
            let mut readings = std::collections::BTreeMap::new();
            readings.insert(
                "vital.health_ratio".to_string(),
                SensorFactValue::Ratio(0.4),
            );
            readings.insert("unmounted.sensor".to_string(), SensorFactValue::Ratio(0.9));
            let out = host
                .step_skeleton(Some(&readings), 1_000)
                .expect("skeleton");
            assert_eq!(out["workspace"], slug, "{out}");
            assert_eq!(
                out["mounted"], 1,
                "{slug}: only the mounted sensor lands: {out}"
            );
            assert_eq!(host.skeleton_tags().get_tag(&health), 0.4, "{slug}");

            // The world persists: a tick without that reading still has it while fresh...
            host.step_skeleton(Some(&std::collections::BTreeMap::new()), 2_500);
            assert_eq!(host.skeleton_tags().get_tag(&health), 0.4, "{slug}");
            // ...and it leaves the tags once older than the limit.
            host.step_skeleton(None, 1_000 + SKELETON_READING_MAX_AGE_MS + 1);
            assert!(
                !host.skeleton_tags().raw_tags().contains_key(&health),
                "{slug}: stale health must leave the tags"
            );
            // Non-skeleton tags stay.
            assert!(host
                .skeleton_tags()
                .raw_tags()
                .contains_key("sys.is_focused"));
        }
    }

    #[test]
    fn the_tick_tracks_creatures_the_pack_declares() {
        let games = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let (w, h) = (640u32, 345u32);
        let mut f = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let px = if (440..500).contains(&x) && (170..215).contains(&y) {
                    [150, 140, 240, 255] // pig pink
                } else if y < 176 {
                    [240, 225, 200, 255]
                } else {
                    [70, 175 + ((x ^ y) & 7) as u8, 100, 255]
                };
                f[i..i + 4].copy_from_slice(&px);
            }
        }
        let rois = std::collections::BTreeMap::new();
        let run = |select: bool| {
            let data = tempfile::tempdir().expect("data");
            let mut host = RustJobDeckHost::open(data.path(), Some(games.clone()), None, 100)
                .expect("open host");
            if select {
                let sel: serde_json::Value = serde_json::from_str(
                    &host.handle_command(r#"{"command":"adapter-select","slug":"minecraft"}"#, 101),
                )
                .expect("select");
                assert_eq!(sel["ok"], true, "{sel}");
            }
            let mut last = serde_json::Value::Null;
            for t in 0..4u64 {
                last = serde_json::from_str(&host.run_bounded_tick(
                    &rois,
                    Some((&f, w, h)),
                    200 + t * 16,
                ))
                .expect("tick");
            }
            last
        };
        let seen = run(true);
        let target = &seen["closed_loop"]["primary_target"];
        assert_eq!(target["lifecycle"], "Confirmed", "{seen}");
        let x = target["x"].as_f64().expect("x");
        assert!((x - 470.0 / 640.0).abs() < 0.03, "tracked at {x}");
        let unselected = run(false);
        assert!(
            unselected["closed_loop"]["primary_target"].is_null(),
            "{unselected}"
        );
    }

    /// AGENTS.md NORMAL mode: a low-level-hook takeover halts the tick as an implicit pause, and
    /// once `guarded_resume` has cleared the hook flag the supervisor resumes through its quiet
    /// window and countdown. Before, the tick gate set the explicit latch, so status reported
    /// `ExplicitlyPaused` long after dispatch had resumed.
    #[test]
    fn ll_takeover_tick_pauses_implicitly_and_supervisor_resumes_after_quiet() {
        use std::sync::atomic::Ordering;
        let data = tempfile::tempdir().expect("data");
        let games = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(data.path(), Some(games), None, 100).expect("open host");
        let sel = host.handle_command(r#"{"command":"adapter-select","slug":"w101"}"#, 101);
        assert!(sel.contains(r#""ok":true"#), "{sel}");
        let rois = std::collections::BTreeMap::new();
        let frame = vec![0x40u8; 1280 * 720 * 4];
        let state = |host: &mut RustJobDeckHost, now: u64| -> serde_json::Value {
            let st: serde_json::Value =
                serde_json::from_str(&host.handle_command(r#"{"command":"status"}"#, now))
                    .expect("status");
            st["dispatch_supervisor"]["state"].clone()
        };

        // Untagged mouse motion: the owner moved the mouse.
        host.ll_hook_state().record_mouse(0);
        let halted: serde_json::Value =
            serde_json::from_str(&host.run_bounded_tick(&rois, Some((&frame, 1280, 720)), 1_000))
                .expect("halted tick");
        assert_eq!(halted["halted"], true, "{halted}");
        assert_eq!(state(&mut host, 1_001), "ImplicitlyPaused");

        // `guarded_resume` clears the hook flags at admission after quiet and a countdown.
        host.ll_hook_state()
            .human_takeover
            .store(false, Ordering::Release);
        host.ll_hook_state()
            .mouse_activity
            .store(false, Ordering::Release);
        let _ = host.run_bounded_tick(&rois, Some((&frame, 1280, 720)), 1_100);
        assert_eq!(state(&mut host, 1_101), "ImplicitlyPaused");
        let _ = host.run_bounded_tick(&rois, Some((&frame, 1280, 720)), 4_100);
        assert_eq!(state(&mut host, 4_101), "ResumePending");
        let _ = host.run_bounded_tick(&rois, Some((&frame, 1280, 720)), 7_200);
        assert_eq!(state(&mut host, 7_201), "Running");
    }

    #[test]
    fn host_exempt_tag_supervisor_sync_and_auto_hud_calib_rois_work_in_bounded_ticks() {
        let data = tempfile::tempdir().expect("data");
        let games = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .join("games");
        let mut host =
            RustJobDeckHost::open(data.path(), Some(games), None, 100).expect("open host");

        // 1. LL hook carries MAELSTROM_LL_EXEMPT_TAG: self-tagged events are exempt, untagged latch.
        let ll_status: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"ll-hook-status"}"#, 101))
                .expect("ll-hook-status");
        assert_eq!(
            ll_status["exempt_tag"].as_u64(),
            Some(crate::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG as u64)
        );
        host.ll_hook_state()
            .record_mouse(crate::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG);
        assert!(!host
            .ll_hook_state()
            .human_takeover
            .load(std::sync::atomic::Ordering::Acquire));

        // 2. DispatchSupervisor mirrors pause/resume and is reported in status.
        let st_run: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"status"}"#, 102))
                .expect("status run");
        assert_eq!(
            st_run["dispatch_supervisor"]["state"], "Running",
            "{st_run}"
        );

        let _ = host.handle_command(r#"{"command":"pause"}"#, 103);
        let st_paused: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"status"}"#, 104))
                .expect("status paused");
        assert_eq!(
            st_paused["dispatch_supervisor"]["state"], "ExplicitlyPaused",
            "{st_paused}"
        );
        let _ = host.handle_command(r#"{"command":"resume"}"#, 105);
        let st_resumed: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"status"}"#, 106))
                .expect("status resumed");
        assert_eq!(
            st_resumed["dispatch_supervisor"]["state"], "Running",
            "{st_resumed}"
        );

        // 3. Selecting w101 and running bounded ticks with EMPTY rois auto-resolves hud-calib.json
        //    and produces increasing CMS frequency on repeated identical frames (not unique per tick).
        let sel = host.handle_command(r#"{"command":"adapter-select","slug":"w101"}"#, 107);
        assert!(sel.contains(r#""ok":true"#), "{sel}");

        let empty_rois = std::collections::BTreeMap::new();
        let frame = vec![0x40u8; 1280 * 720 * 4];
        let t1: serde_json::Value = serde_json::from_str(&host.run_bounded_tick(
            &empty_rois,
            Some((&frame, 1280, 720)),
            108,
        ))
        .expect("tick 1");
        let t2: serde_json::Value = serde_json::from_str(&host.run_bounded_tick(
            &empty_rois,
            Some((&frame, 1280, 720)),
            109,
        ))
        .expect("tick 2");
        assert_eq!(t1["ok"], true, "{t1}");
        assert_eq!(t2["ok"], true, "{t2}");
        // Auto-resolved hud-calib.json means vital.health_ratio produces a real ratio, not missing-roi!
        assert_eq!(
            t1["readings"]["vital.health_ratio"]["kind"], "ratio",
            "expected auto-resolved hud-calib ROI for vital.health_ratio: {t1}"
        );
        let f1 = t1["closed_loop"]["cms_frequency_upper_bound"]
            .as_u64()
            .unwrap_or(0);
        let f2 = t2["closed_loop"]["cms_frequency_upper_bound"]
            .as_u64()
            .unwrap_or(0);
        assert!(
            f2 > f1,
            "repeated idle ticks should increase CMS scene count (f1={f1}, f2={f2})"
        );
    }

    #[test]
    fn p13_preflight_and_onboard_attach_enforce_full_sha256_pins() {
        let data = tempfile::tempdir().expect("data");
        let games_tmp = tempfile::tempdir().expect("games");
        let mc_dir = games_tmp.path().join("minecraft");
        std::fs::create_dir_all(&mc_dir).expect("mkdir minecraft");

        let make_pe = |code: &[u8]| -> Vec<u8> {
            let mut pe = vec![0u8; 0x58 + 40 + code.len()];
            pe[..2].copy_from_slice(b"MZ");
            pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
            pe[0x40..0x44].copy_from_slice(b"PE\0\0");
            pe[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
            let table = 0x58;
            pe[table..table + 5].copy_from_slice(b".text");
            pe[table + 8..table + 12].copy_from_slice(&(code.len() as u32).to_le_bytes());
            pe[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
            pe[table + 16..table + 20].copy_from_slice(&(code.len() as u32).to_le_bytes());
            pe[table + 20..table + 24].copy_from_slice(&((table + 40) as u32).to_le_bytes());
            pe[table + 36..table + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
            pe[table + 40..].copy_from_slice(code);
            pe
        };

        let exe_a = games_tmp.path().join("client_a.exe");
        let exe_b = games_tmp.path().join("client_b.exe");
        std::fs::write(&exe_a, make_pe(&[0x90, 0xC3])).expect("write a");
        std::fs::write(&exe_b, make_pe(&[0x31, 0xC0, 0xC3])).expect("write b");

        let seed_manifest = r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"auto"}"#;
        let (pinned_a, sha_a, manifest_a) = crate::client_preflight::pin_manifest_from_executable(
            seed_manifest,
            &exe_a,
            "mc-1.21.4",
        )
        .expect("pin a");
        assert_eq!(pinned_a, format!("mc-1.21.4-sha256:{sha_a}"));
        assert_eq!(sha_a.len(), 64);

        let (_pinned_b, _sha_b, manifest_b) =
            crate::client_preflight::pin_manifest_from_executable(
                seed_manifest,
                &exe_b,
                "mc-1.21.4",
            )
            .expect("pin b");

        std::fs::write(mc_dir.join("manifest.json"), &manifest_a).expect("write manifest a");
        let mut host =
            RustJobDeckHost::open(data.path(), Some(games_tmp.path().to_path_buf()), None, 200)
                .expect("open host");

        #[cfg(windows)]
        let (real_hwnd, self_pid) = {
            use windows::core::w;
            use windows::Win32::System::Threading::GetCurrentProcessId;
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
            };
            // SAFETY: Creates a lightweight message-only `STATIC` window in this test process.
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("p13-fixture"),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            }
            .expect("create message window");
            let pid = unsafe { GetCurrentProcessId() };
            (hwnd.0 as usize as u64, u64::from(pid))
        };
        #[cfg(not(windows))]
        let (real_hwnd, self_pid) = (0x4242u64, 9001u64);

        let probe_a = crate::client_probe::MockClientProcessProbe {
            sample: maelstrom_core::maelstrom_vm::ClientMemorySample {
                process_id: self_pid as u32,
                image_hash: sha_a.clone(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };

        // (a) Pin from matching image, `preflight-window` with the manifest alone -> ok: true.
        let req_a = serde_json::json!({
            "command": "preflight-window",
            "hwnd": real_hwnd,
            "slug": "minecraft",
        });
        let res_a: serde_json::Value =
            serde_json::from_str(&host.evaluate_preflight_window_with_probe(&req_a, &probe_a))
                .expect("parse a");
        assert_eq!(res_a["ok"], true, "{res_a}");

        // (b) Pin from a different binary, same call -> ok: false naming manifest pinned mismatch.
        std::fs::write(mc_dir.join("manifest.json"), &manifest_b).expect("write manifest b");
        let res_b: serde_json::Value =
            serde_json::from_str(&host.evaluate_preflight_window_with_probe(&req_a, &probe_a))
                .expect("parse b");
        assert_eq!(res_b["ok"], false, "{res_b}");
        assert!(
            res_b["error"]
                .as_str()
                .unwrap_or("")
                .contains("manifest pinned"),
            "expected manifest pinned mismatch: {res_b}"
        );

        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
            let _ = DestroyWindow(HWND(real_hwnd as isize as *mut std::ffi::c_void));
        }

        // (c) `onboard-start` in Play mode with a lease held and no hwnd or process_name -> HardBlock.
        let sel = host.handle_command(r#"{"command":"adapter-select","slug":"minecraft"}"#, 201);
        assert!(sel.contains(r#""ok":true"#), "{sel}");
        let acq = host.handle_command(r#"{"command":"lease-acquire","owner":"p13-test"}"#, 202);
        assert!(acq.contains(r#""ok":true"#), "{acq}");
        let res_c: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"onboard-start","slug":"minecraft","mode":"Play","profile":"dry_run"}"#,
            203,
        ))
        .expect("parse c");
        assert_eq!(res_c["report"]["disposition"], "hard_block", "{res_c}");
        assert!(
            res_c["report"]["block_reason"]
                .as_str()
                .unwrap_or("")
                .contains("Play and Calibrate modes require a resolved target HWND"),
            "{res_c}"
        );
        let _ = host.handle_command(r#"{"command":"lease-release"}"#, 204);

        // (d) `onboard-start` Observe with `expected_image_sha256` and no window -> HardBlock.
        let req_d = serde_json::json!({
            "command": "onboard-start",
            "slug": "minecraft",
            "mode": "Observe",
            "profile": "dry_run",
            "expected_image_sha256": sha_a,
        });
        let res_d: serde_json::Value =
            serde_json::from_str(&host.handle_command(&req_d.to_string(), 205)).expect("parse d");
        assert_eq!(res_d["report"]["disposition"], "hard_block", "{res_d}");
    }

    #[test]
    fn p38_host_exact_generation_revocation_releases_before_handoff_and_rejects_stale_gen() {
        let data = tempfile::tempdir().expect("data");
        let mut host = RustJobDeckHost::open(data.path(), None, None, 300).expect("open host");

        let acq1: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"lease-acquire","owner":"p38"}"#, 301),
        )
        .expect("acq1");
        assert_eq!(acq1["ok"], true, "{acq1}");
        assert_eq!(acq1["generation"], 1, "{acq1}");

        // Revoke exact generation 1 -> releases lease and latches takeover.
        let rev1: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"lease-revoke-generation","generation":1,"trip_takeover":true}"#,
            302,
        ))
        .expect("rev1");
        assert_eq!(rev1["ok"], true, "{rev1}");
        assert_eq!(rev1["held"], false, "{rev1}");
        assert_eq!(rev1["human_takeover"], true, "{rev1}");

        // Clear takeover latch, acquire generation 2, and verify delayed generation 1 revoke fails
        // closed without dropping generation 2's lease.
        let _ = host.handle_command(r#"{"command":"ll-hook-reset"}"#, 303);
        let acq2: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"lease-acquire","owner":"p38-next"}"#, 304),
        )
        .expect("acq2");
        assert_eq!(acq2["ok"], true, "{acq2}");
        assert_eq!(acq2["generation"], 2, "{acq2}");

        let stale_rev: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"lease-revoke-generation","generation":1,"trip_takeover":true}"#,
            305,
        ))
        .expect("stale rev");
        assert_eq!(stale_rev["ok"], false, "{stale_rev}");
        assert_eq!(stale_rev["held"], true, "{stale_rev}");

        let ls: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"lease-status"}"#, 306))
                .expect("lease-status");
        assert_eq!(ls["held"], true, "{ls}");
    }

    #[test]
    fn multi_radix_canvas_projects_resident_sensors_bgra_luma_and_haar_energy() {
        let data = tempfile::tempdir().expect("data");
        let mut host = RustJobDeckHost::open(data.path(), None, None, 400).expect("open host");

        // Ingest a validated resident observation with 80% health and 90° (pi/2 rad) yaw.
        let ingest_req = serde_json::json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "observation_id": "obs-mr-1",
                    "game_id": "wizard101",
                    "provider_id": "sensor-test",
                    "target_pid": 4242,
                    "target_hwnd": 0x1234,
                    "sequence": 1,
                    "captured_ms": 401,
                    "provider_present": true
                },
                "zone": "COMMONS",
                "yaw_rad": std::f64::consts::FRAC_PI_2,
                "observed_vitals": {
                    "health_ratio": 0.80,
                    "mana_ratio": 0.50
                }
            }
        });
        let ing: serde_json::Value =
            serde_json::from_str(&host.handle_command(&ingest_req.to_string(), 401))
                .expect("ingest");
        assert_eq!(ing["ok"], true, "{ing}");

        // Build an 8x8 BGRA frame with a bright checkerboard so Haar wavelet detail energy > 0.
        let mut bgra = Vec::with_capacity(8 * 8 * 4);
        for y in 0..8 {
            for x in 0..8 {
                let v = if (x + y) % 2 == 0 { 240u8 } else { 15u8 };
                bgra.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let canvas_req = serde_json::json!({
            "command": "multi-radix-canvas",
            "bgra": bgra,
            "width": 8,
            "height": 8,
            "haar_energy_floor": 10,
            "vlm_wake_threshold": 8,
            "sensor_readings": [
                { "sensor": "zone-route", "hops": 4 }
            ]
        });
        let out: serde_json::Value =
            serde_json::from_str(&host.handle_command(&canvas_req.to_string(), 402))
                .expect("canvas");
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["frame_projected"], true, "{out}");
        assert_eq!(out["wake_vlm"], true, "{out}");
        // Lease + Budget (from 0.80 health) + Heading (from pi/2 yaw) + ZoneRoute = 4 readings!
        assert_eq!(out["sensor_report"]["written"], 4, "{out}");
        assert!(
            out["haar_active_tiles"].as_u64().unwrap_or(0) > 0,
            "checkerboard luma projection should raise Haar detail energy: {out}"
        );
    }

    #[test]
    fn resume_fails_closed_on_ll_latch_recovery_notice_and_implicit_pause_and_data_snapshot_works()
    {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 100).expect("open host");

        // 1. Explicit pause -> recovery notice blocks resume without clearing `paused`.
        let _ = host.handle_command(r#"{"command":"pause"}"#, 110);
        std::fs::write(
            tmp.path().join("input-recovery-required.txt"),
            b"stuck-key-audit",
        )
        .expect("write recovery");
        let refused_rec: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"resume"}"#, 120))
                .expect("json");
        assert_eq!(refused_rec["ok"], false, "{refused_rec}");
        assert_eq!(refused_rec["paused"], true, "{refused_rec}");
        assert_eq!(refused_rec["recovery_required"], true, "{refused_rec}");
        std::fs::remove_file(tmp.path().join("input-recovery-required.txt")).expect("rm recovery");

        // 2. LL human_takeover latch blocks resume.
        host.ll_hook_state
            .human_takeover
            .store(true, std::sync::atomic::Ordering::Release);
        let refused_ll: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"resume"}"#, 130))
                .expect("json");
        assert_eq!(refused_ll["ok"], false, "{refused_ll}");
        assert_eq!(refused_ll["ll_latched"], true, "{refused_ll}");
        host.ll_hook_state
            .human_takeover
            .store(false, std::sync::atomic::Ordering::Release);

        // 3. Once latches and recovery notice clear, explicit pause resumes cleanly.
        let resumed: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"resume"}"#, 140))
                .expect("json");
        assert_eq!(resumed["ok"], true, "{resumed}");
        assert_eq!(resumed["paused"], false, "{resumed}");

        // 4. Normal-mode ImplicitlyPaused refuses manual `resume` shortcut before quiet+countdown.
        host.dispatch_supervisor.implicit_pause(
            maelstrom_core::dispatch_supervisor::PauseTrigger::MouseActivity,
            200.0,
        );
        let refused_imp: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"resume"}"#, 250))
                .expect("json");
        assert_eq!(refused_imp["ok"], false, "{refused_imp}");

        // 5. Read-only `data-snapshot` returns categorized DataService state.
        let snap: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"data-snapshot"}"#, 260))
                .expect("json");
        assert_eq!(snap["ok"], true, "{snap}");
        assert!(snap.get("snapshot").is_some(), "{snap}");

        // 6. Read-only `shadow-ecs-tick` evaluates GameLexiconPack -> EmulatorBrain -> MultiRadixStateFrame.
        let w101_lex = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("games/w101/lexicon.json"),
        )
        .expect("read w101 lexicon");
        let cmd = serde_json::json!({
            "command": "shadow-ecs-tick",
            "lexicon_json": w101_lex,
            "active_exploration": true,
        })
        .to_string();
        let ecs_rep: serde_json::Value =
            serde_json::from_str(&host.handle_command(&cmd, 270)).expect("json");
        assert_eq!(ecs_rep["ok"], true, "{ecs_rep}");
        assert_eq!(ecs_rep["workspace_id"], "w101", "{ecs_rep}");
        assert_eq!(ecs_rep["command_ok"], true, "{ecs_rep}");
        assert!(ecs_rep["dirty_multiradix_cells"].as_u64().unwrap_or(0) > 0);
    }

    #[cfg(windows)]
    #[test]
    fn persistent_named_pipe_loop_serves_multi_request_session_and_propagates_host_clock() {
        use std::fs::OpenOptions;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;
        use std::thread;

        let tmp = tempfile::tempdir().expect("tempdir");
        let pipe = format!(
            r"\\.\pipe\maelstrom-persistent-test-{}-{}",
            std::process::id(),
            9917
        );
        let clock_val = Arc::new(AtomicU64::new(1_000));
        let clock_srv = Arc::clone(&clock_val);
        let data_root = tmp.path().to_path_buf();
        let server_pipe = pipe.clone();
        let handle = thread::spawn(move || {
            let mut host = RustJobDeckHost::open(&data_root, None, None, 1_000)
                .expect("open host")
                .with_monotonic_clock(move || clock_srv.fetch_add(16, Ordering::SeqCst));
            serve_named_pipe_loop(&server_pipe, None, &mut host)
        });

        let mut client = None;
        for _ in 0..200 {
            if let Ok(f) = OpenOptions::new().read(true).write(true).open(&pipe) {
                client = Some(f);
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut client = client.expect("connect persistent named pipe");

        // Send 5 framed requests over the exact same open Win32 pipe handle without reconnecting!
        for expected_seq in 1..=4 {
            write_frame(&mut client, br#"{"command":"host-tick"}"#).expect("write host-tick");
            let resp_bytes = read_frame(&mut client).expect("read host-tick");
            let v: serde_json::Value = serde_json::from_slice(&resp_bytes).expect("json");
            assert_eq!(v["ok"], true, "{v}");
            assert_eq!(v["operation_id"], format!("tick-{expected_seq}"));
        }

        // Send stop as the 5th request on the same handle and verify clean server exit.
        write_frame(&mut client, br#"{"command":"stop"}"#).expect("write stop");
        let stop_bytes = read_frame(&mut client).expect("read stop");
        let stop_v: serde_json::Value = serde_json::from_slice(&stop_bytes).expect("json");
        assert_eq!(stop_v["ok"], true, "{stop_v}");
        drop(client);

        handle.join().expect("join").expect("serve_named_pipe_loop");
        assert!(
            clock_val.load(Ordering::SeqCst) > 1_000,
            "serve_named_pipe_loop must advance and propagate host monotonic clock"
        );
        assert!(
            tmp.path()
                .join("operations")
                .join("seq_highwater.txt")
                .exists(),
            "lightweight tick must persist seq_highwater.txt without tick-N directories"
        );
        assert!(
            !tmp.path().join("operations").join("tick-1").exists(),
            "lightweight tick must not create operations/tick-1 directory"
        );
    }

    #[test]
    fn host_run_card_dry_trials_are_graded_not_counted_and_curriculum_and_host_reload_enforce_gates(
    ) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("root")
            .join("games");
        let mut host =
            RustJobDeckHost::open(tmp.path(), Some(repo_games), None, 100).expect("open host");

        // Build synthetic textured before/after frames where after zooms 1.03x (MoveForward looming).
        let (w, h) = (120u32, 96u32);
        let mut before = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let fx = x as f64 * 0.14;
                let fy = y as f64 * 0.11;
                let v = (128.0
                    + 55.0 * (fx.sin() * fy.cos())
                    + 35.0 * ((fx * 0.37 + 1.1).cos())
                    + 25.0 * ((fy * 0.43 - 0.7).sin()))
                .clamp(20.0, 235.0) as u8;
                let i = ((y * w + x) * 4) as usize;
                before[i] = v;
                before[i + 1] = v;
                before[i + 2] = v;
                before[i + 3] = 255;
            }
        }
        let cx = w as f64 * 0.5;
        let cy = h as f64 * 0.42;
        let zoom = 1.03f64;
        let mut after_fwd = vec![0u8; before.len()];
        for y in 0..h {
            for x in 0..w {
                let sx = (cx + (x as f64 - cx) / zoom)
                    .round()
                    .clamp(0.0, (w - 1) as f64) as u32;
                let sy = (cy + (y as f64 - cy) / zoom)
                    .round()
                    .clamp(0.0, (h - 1) as f64) as u32;
                let dst = ((y * w + x) * 4) as usize;
                let src = ((sy * w + sx) * 4) as usize;
                after_fwd[dst..dst + 4].copy_from_slice(&before[src..src + 4]);
            }
        }

        let candidate_manifest = r#"{
            "schema_version": 1,
            "game_id": "minecraft",
            "pack_revision": "0.2.0",
            "game_build_fingerprint": "9138ed5c5a213c3de891f56693542c6de1f5258b04fac4889ac37233785a700e",
            "requires_functions": {
                "SprintForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" }
            }
        }"#;

        // 1. Acquire lease, verify host-reload refuses while lease is held!
        let acq: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"lease-acquire","owner":"calib-test"}"#, 110),
        )
        .expect("acq");
        assert_eq!(acq["ok"], true);

        let src_bin = tmp.path().join("fake-runner.exe");
        std::fs::write(&src_bin, b"MZ-runner-test").expect("write fake bin");
        let reload_denied: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "host-reload",
                    "source_exe": src_bin.to_string_lossy(),
                })
                .to_string(),
                115,
            ),
        )
        .expect("reload_denied");
        assert_eq!(reload_denied["ok"], false, "{reload_denied}");

        // 2. Play mode refuses Candidate binding fail-closed.
        let play_denied: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "run-card",
                    "mode": "Play",
                    "dry_run": true,
                    "manifest_json": candidate_manifest,
                    "action_id": "SprintForward",
                    "grader": "radial_zoom_forward",
                    "width": w,
                    "height": h,
                    "before_bgra": before,
                    "after_bgra": after_fwd,
                })
                .to_string(),
                120,
            ),
        )
        .expect("play_denied");
        assert_eq!(play_denied["ok"], false, "{play_denied}");

        // 3. Manual override dispatches under lease with provenance=manual_override and zero tally credit.
        let ov: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "override-actuate",
                    "dry_run": true,
                    "manifest_json": candidate_manifest,
                    "action_id": "SprintForward",
                    "hold_ms": 20,
                })
                .to_string(),
                125,
            ),
        )
        .expect("override");
        assert_eq!(ov["ok"], true, "{ov}");
        assert_eq!(ov["counted_for_calibration"], false);

        // 4. Three dry Calibrate passes are graded and leave evidence but are never counted:
        // nothing was sent, so nothing was measured (promotion itself is tested on the ledger
        // in calibration_runner).
        for step in 1..=3 {
            let rep: serde_json::Value = serde_json::from_str(
                &host.handle_command(
                    &serde_json::json!({
                        "command": "run-card",
                        "mode": "Calibrate",
                        "dry_run": true,
                        "manifest_json": candidate_manifest,
                        "trial_id": format!("trial_{step}"),
                        "evidence_dir": tmp.path().join("ev").to_string_lossy(),
                        "countdown_ms": 5_000,
                        "action_id": "SprintForward",
                        "hold_ms": 50,
                        "require_drop_ahead_safe": true,
                        "grader": "radial_zoom_forward",
                        "width": w,
                        "height": h,
                        "before_bgra": before,
                        "after_bgra": after_fwd,
                    })
                    .to_string(),
                    130 + step * 10,
                ),
            )
            .expect("cal_rep");
            assert_eq!(rep["ok"], true, "{rep}");
            assert_eq!(rep["verdict"]["passed"], true, "{rep}");
            assert_eq!(rep["counted_for_calibration"], false, "{rep}");
            assert!(rep["receipt"].is_null(), "{rep}");
            assert_eq!(rep["cleanup_verified"], true, "{rep}");
            // Monitoring evidence: both graded frames and the verdict, per trial (a dry run
            // has no countdown: nothing is sent).
            let ev = tmp.path().join("ev").join(format!("trial_{step}"));
            assert!(ev.join(format!("before_{w}x{h}.bgra")).is_file());
            assert!(ev.join(format!("after_{w}x{h}.bgra")).is_file());
            let saved: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(ev.join("trial.json")).unwrap())
                    .unwrap();
            assert_eq!(saved["counted_for_calibration"], false);
        }
        // 4b. A position-graded trial whose before frame shows no coordinates (a screen over
        // the HUD) is refused before anything is sent and is never counted.
        let no_hud: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "run-card",
                    "mode": "Calibrate",
                    "dry_run": true,
                    "manifest_json": candidate_manifest,
                    "trial_id": "no_hud",
                    "action_id": "SprintForward",
                    "hold_ms": 50,
                    "grader": "position_moved",
                    "width": w,
                    "height": h,
                    "before_bgra": before,
                    "after_bgra": after_fwd,
                })
                .to_string(),
                175,
            ),
        )
        .expect("no_hud");
        assert_eq!(no_hud["ok"], false, "{no_hud}");
        assert_eq!(no_hud["sent"], false, "{no_hud}");
        assert_eq!(no_hud["counted_for_calibration"], false, "{no_hud}");
        assert!(
            no_hud["error"]
                .as_str()
                .unwrap_or("")
                .starts_with("precondition:"),
            "{no_hud}"
        );
        // 4c. A zero-distance look is refused, not counted against TurnCamera.
        let zero_look: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "run-card",
                    "mode": "Calibrate",
                    "dry_run": true,
                    "manifest_json": candidate_manifest,
                    "trial_id": "zero_look",
                    "relative_look": { "dx": 0, "dy": 0 },
                    "grader": "phase_shift_nonzero",
                    "width": w,
                    "height": h,
                    "before_bgra": before,
                    "after_bgra": before,
                })
                .to_string(),
                178,
            ),
        )
        .expect("zero_look");
        assert_eq!(zero_look["ok"], false, "{zero_look}");
        assert_eq!(zero_look["counted_for_calibration"], false, "{zero_look}");
        // 4d. Walking while turning: the hold sends look steps while the key is down.
        let look_hold: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "run-card",
                    "mode": "Calibrate",
                    "dry_run": true,
                    "manifest_json": candidate_manifest,
                    "trial_id": "look_hold",
                    "action_id": "SprintForward",
                    "hold_ms": 200,
                    "look_during_hold": { "dx": 4, "dy": 0, "every_ms": 50 },
                    "grader": "radial_zoom_forward",
                    "width": w,
                    "height": h,
                    "before_bgra": before,
                    "after_bgra": after_fwd,
                })
                .to_string(),
                180,
            ),
        )
        .expect("look_hold");
        assert_eq!(look_hold["ok"], true, "{look_hold}");
        assert_eq!(look_hold["looks_sent"], 4, "{look_hold}");
        assert_eq!(look_hold["counted_for_calibration"], false, "{look_hold}");
        // 5. Release lease and verify host-reload stages verified shadow runner cleanly.
        let _ = host.handle_command(r#"{"command":"lease-release"}"#, 200);
        let reload_ok: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "host-reload",
                    "source_exe": src_bin.to_string_lossy(),
                })
                .to_string(),
                210,
            ),
        )
        .expect("reload_ok");
        assert_eq!(reload_ok["ok"], true, "{reload_ok}");

        // 6. Ring 1 + Ring 2 pipe integration: autocalibrate anti-cheat clamp, SQCF, governor, & Markov veto.
        let ac_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"autocalibrate-step","slug":"apex","phase":"cold_disk_recon","entries":["EasyAntiCheat.dll"],"requested_detent":2}"#,
            220,
        ))
        .expect("ac_rep");
        assert_eq!(ac_rep["ok"], true, "{ac_rep}");
        assert_eq!(ac_rep["max_allowed_detent"], 0);

        let gov_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"gamer-governor-eval","ttf_ms":300,"ttr_ms":400,"commanded_speed_norm":0.8,"observed_motion_norm":0.05}"#,
            230,
        ))
        .expect("gov_rep");
        assert_eq!(gov_rep["ok"], true, "{gov_rep}");
        assert_eq!(gov_rep["survival_tier"], "LethalInterlock");

        let _ = host.handle_command(
            r#"{"command":"markov-troubleshoot-eval","observe":{"from_state":1,"affordance_id":10,"to_state":2,"pain_q16":50000,"award_q16":20000}}"#,
            240,
        );
        let _ = host.handle_command(
            r#"{"command":"markov-troubleshoot-eval","observe":{"from_state":1,"affordance_id":20,"to_state":3,"pain_q16":0,"award_q16":15000}}"#,
            245,
        );
        let qam_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"markov-troubleshoot-eval","current_state":1,"legal_affordances":[10,20],"horizon_steps":3}"#,
            250,
        ))
        .expect("qam_rep");
        assert_eq!(qam_rep["ok"], true, "{qam_rep}");
        assert_eq!(qam_rep["verdict"]["recommended_affordance"], 20);
        assert_eq!(qam_rep["verdict"]["vetoed_greedy_affordance"], 10);

        let sqcf_rep: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"sqcf-generate"}"#, 260))
                .expect("sqcf");
        assert_eq!(sqcf_rep["ok"], true, "{sqcf_rep}");

        // 7. Ring 3 + Ring 4 pipe integration: FocusMux, Steward router, Refinery, Twin, Traits, & Remote Gateway.
        let fm_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"focus-mux-eval","supports_vigem_gamepad":true,"permeability":"SemiPermeableWidgets","in_widget_bounds":true}"#,
            270,
        ))
        .expect("fm_rep");
        assert_eq!(fm_rep["ok"], true, "{fm_rep}");
        assert_eq!(fm_rep["glass_intercept"], true);

        let st_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"steward-route-eval","endpoints":[{"endpoint_id":"wan","locality":"RemoteService","base_url":"https://wan","host_ip":"8.8.8.8","model_name":"m","estimated_vram_mib":0}],"sample_raw_response":"I cannot assist with attacking targets."}"#,
            275,
        ))
        .expect("st_rep");
        assert_eq!(st_rep["ok"], true, "{st_rep}");
        assert!(st_rep["refusal_trap"].is_object());

        let ref_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"refinery-distill-segment","spans":[{"span_id":7,"raw_frame_bytes":1024,"delta_twin_surprise":0.9,"pain_signal":0.8,"causal_transition_repeats":1,"background_clutter_variance":0.1,"observed_reaction_ms":0,"pinned":true}]}"#,
            280,
        ))
        .expect("ref_rep");
        assert_eq!(ref_rep["ok"], true, "{ref_rep}");
        assert_eq!(ref_rep["yield"]["reclaimed_frame_bytes"], 0);

        let dt_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"digital-twin-eval","predicted_action_id":1,"observed_human_action_id":9}"#,
            285,
        ))
        .expect("dt_rep");
        assert_eq!(dt_rep["ok"], true, "{dt_rep}");
        assert_eq!(dt_rep["divergence"]["pin_socratic_micro_span"], true);

        let gw_bad: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"remote-gateway-authorize","bind_ip":"0.0.0.0"}"#,
            290,
        ))
        .expect("gw_bad");
        assert_eq!(gw_bad["ok"], false);

        // 8. PROP-WASD-SIGMADELTA-01 + P-48 retired example host probes (wasd-modulate-step, menu-hop, probes).
        let wasd_rep: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"wasd-modulate-step","dry_run":true,"heading_error_rad":0.3927,"throttle_norm":1.0,"combat_target_lock":true,"pace_gear":"Sprint"}"#,
            295,
        ))
        .expect("wasd_rep");
        assert_eq!(wasd_rep["ok"], true, "{wasd_rep}");
        assert_eq!(wasd_rep["chord"]["w"], true);
        assert_eq!(wasd_rep["chord"]["sprint_mod"], true);

        let wasd_rst: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"wasd-modulate-step","reset":true}"#, 296),
        )
        .expect("wasd_rst");
        assert_eq!(wasd_rst["ok"], true);
        assert_eq!(wasd_rst["chord"]["w"], false);

        // Prohibited keep_out menu-hop fails closed; safe dry-run menu-hop verifies expect/gone labels.
        let hop_blocked: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"menu-hop","label":"Delete World","dry_run":true}"#,
            297,
        ))
        .expect("hop_blocked");
        assert_eq!(hop_blocked["ok"], false);

        let hop_ok: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"menu-hop","label":"Play","dry_run":true,"resolved_center_px":[420,540],"labels_after":["Worlds"],"expect_labels":["Worlds"],"gone_labels":["Play"]}"#,
            298,
        ))
        .expect("hop_ok");
        assert_eq!(hop_ok["ok"], true, "{hop_ok}");
        assert_eq!(hop_ok["hop_verified"], true);

        let inv_rep: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "probe-visual-invariant",
                    "width": w,
                    "height": h,
                    "frames_bgra": [&before, &after_fwd],
                })
                .to_string(),
                299,
            ),
        )
        .expect("inv_rep");
        assert_eq!(inv_rep["ok"], true, "{inv_rep}");

        // 9. Unified Executive Operating-State Loop (`executive-frame` + `executive-step` A->B->A epoch fence).
        let _ = host.handle_command(r#"{"command":"adapter-select","slug":"minecraft"}"#, 300);
        let _ = host.handle_command(r#"{"command":"connect","hwnd":4096}"#, 301);
        let ef1: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"executive-frame","apply_realtime_qos":true}"#,
            302,
        ))
        .expect("ef1");
        assert_eq!(ef1["ok"], true, "{ef1}");
        let epoch1 = ef1["epoch"].as_u64().expect("epoch1");

        // Switch target HWND -> bumps epoch, rejecting stale epoch1 ExecutionRequest fail-closed!
        let _ = host.handle_command(r#"{"command":"connect","hwnd":8192}"#, 303);
        let _ = host.handle_command(r#"{"command":"lease-acquire","owner":"exec-test"}"#, 304);
        let stale_exec: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "executive-step",
                    "dry_run_pin_verified": true,
                    "request": {
                        "envelope": {
                            "schema_version": 1,
                            "correlation_id": "c-1",
                            "causation_id": null,
                            "idempotency_key": "idem-stale",
                            "deprecation": null,
                            "payload": "MoveForward"
                        },
                        "workspace_id": "minecraft",
                        "target_epoch": epoch1,
                        "observed_identity": null,
                        "permission": "Calibrate",
                        "capability_verb": "Navigate",
                        "native_label": "MoveForward",
                        "binding_status": "Candidate",
                        "somatic_frame": null,
                        "budget_ms": 100,
                        "preconditions": [],
                        "postconditions": [],
                        "provenance": "host_card"
                    }
                })
                .to_string(),
                305,
            ),
        )
        .expect("stale_exec");
        assert_eq!(stale_exec["ok"], false, "{stale_exec}");
        let active_ep = stale_exec["frame"]["epoch"].as_u64().expect("active_ep");
        assert!(active_ep > epoch1);

        // Fresh epoch ExecutionRequest under Calibrate passes; Crown Shop is vetoed by PreservationPolicy!
        let valid_exec: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "executive-step",
                    "dry_run_pin_verified": true,
                    "request": {
                        "envelope": {
                            "schema_version": 1,
                            "correlation_id": "c-2",
                            "causation_id": null,
                            "idempotency_key": "idem-fresh",
                            "deprecation": null,
                            "payload": "MoveForward"
                        },
                        "workspace_id": "minecraft",
                        "target_epoch": active_ep,
                        "observed_identity": null,
                        "permission": "Calibrate",
                        "capability_verb": "Navigate",
                        "native_label": "MoveForward",
                        "binding_status": "Candidate",
                        "somatic_frame": null,
                        "budget_ms": 100,
                        "preconditions": [],
                        "postconditions": [],
                        "provenance": "host_card"
                    }
                })
                .to_string(),
                306,
            ),
        )
        .expect("valid_exec");
        assert_eq!(valid_exec["ok"], true, "{valid_exec}");

        // 10. Vibe-Compiler + Tri-Plane Dialogue (`load_vibe_directive`, `evaluate_npc_dialogue`,
        //     `evaluate_peer_social` pausing host cleanly on direct whisper / GM human check).
        let vibe_load: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "executive-step",
                    "known_tags": ["sys.health_pct", "item.iron_armor"],
                    "max_allowed_detent": 0,
                    "requested_detent": 2,
                    "load_vibe_directive": {
                        "directive_id": 501,
                        "workspace_id": "minecraft",
                        "natural_intent": "Keep health above half, grab diamond ore, don't touch iron armor, whisper-pause for 20 min",
                        "attached_recording_span": [100, 300],
                        "player_report_pin": null
                    }
                })
                .to_string(),
                307,
            ),
        )
        .expect("vibe_load");
        assert_eq!(vibe_load["ok"], true, "{vibe_load}");
        assert_eq!(vibe_load["job_card"]["requested_detent"], 0);
        assert_eq!(
            vibe_load["ambiguity_pins"].as_array().expect("pins").len(),
            1
        );

        let social_whisper: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "executive-step",
                    "evaluate_peer_social": {
                        "sender_display_name": "CoopPlayer",
                        "kind": "DirectWhisper",
                        "message_text": "ready for the stronghold?",
                        "currently_in_lethal_combat": false
                    }
                })
                .to_string(),
                308,
            ),
        )
        .expect("social_whisper");
        assert_eq!(social_whisper["ok"], true, "{social_whisper}");
        assert_eq!(social_whisper["host_paused"], true);
        let _ = host.handle_command(r#"{"command":"resume"}"#, 309);

        // 11. Typed `/umwelt` VFS read + DirectorCue leash switch + GM EpistemicSideQuest tether.
        let umwelt_read: serde_json::Value = serde_json::from_str(&host.handle_command(
            r#"{"command":"executive-frame","umwelt_read":"/umwelt/self/homeostasis"}"#,
            310,
        ))
        .expect("umwelt_read");
        assert_eq!(umwelt_read["ok"], true, "{umwelt_read}");
        assert!(umwelt_read["umwelt_projection"].is_string());

        let leash_cue: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "executive-step",
                    "director_cue": { "SetAutonomyLeash": "TetheredExplorer" }
                })
                .to_string(),
                311,
            ),
        )
        .expect("leash_cue");
        assert_eq!(leash_cue["ok"], true, "{leash_cue}");
        assert_eq!(leash_cue["autonomy_tier"], "TetheredExplorer");

        let sq_resp: serde_json::Value = serde_json::from_str(
            &host.handle_command(
                &serde_json::json!({
                    "command": "executive-step",
                    "current_vitals_q16": 58000,
                    "propose_side_quest": {
                        "quest_id": 88,
                        "archetype": "FrontierCartography",
                        "gm_pitch": "Scout side archway",
                        "expected_info_gain_q16": 40000,
                        "estimated_hazard_q16": 3000,
                        "max_detour_ticks": 900,
                        "max_tether_radius_norm": 12000,
                        "resume_policy": "ReturnToBreadcrumb"
                    }
                })
                .to_string(),
                312,
            ),
        )
        .expect("sq_resp");
        assert_eq!(sq_resp["disposition"], "AutoApprovedMicroDetour");
        let _ = host.handle_command(r#"{"command":"lease-release"}"#, 313);
    }
}

/// Builds the run-card camera move from JSON. With `shape` ("circle" | "figure8") and
/// `radius`: that closed path over the duration (`LookSchedule::shape`). With
/// `total_dx`/`total_dy`: an eased turn of
/// exactly that many counts over `duration_ms` (default `default_duration_ms`), ramping in
/// and out over `ramp_ms` (default a quarter of the duration) in 8 ms steps, about two per
/// 60 Hz frame. Otherwise `(dx, dy)` every `every_ms` (10-1000, default 50) for the
/// duration. `max_step_px` (1-400, default 200) bounds each delta.
fn look_schedule_from_json(
    l: &serde_json::Value,
    default_duration_ms: u64,
) -> crate::safe_input_actuator::LookSchedule {
    use crate::safe_input_actuator::{LookSchedule, LookShape};
    let int = |k: &str| l.get(k).and_then(|v| v.as_i64());
    let max_step = int("max_step_px").unwrap_or(200).clamp(1, 400) as i32;
    let duration = l
        .get("duration_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(default_duration_ms)
        .min(4_000);
    let shape = match l.get("shape").and_then(|v| v.as_str()) {
        Some("circle") => Some(LookShape::Circle),
        Some("figure8") => Some(LookShape::FigureEight),
        _ => None,
    };
    if let Some(shape) = shape {
        let ramp = l
            .get("ramp_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(duration / 4);
        let radius = l
            .get("radius")
            .and_then(|v| v.as_f64())
            .unwrap_or(200.0)
            .clamp(1.0, 2_000.0);
        return LookSchedule::shape(shape, radius, duration, ramp, 8, max_step);
    }
    if int("total_dx").is_some() || int("total_dy").is_some() {
        let ramp = l
            .get("ramp_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(duration / 4);
        LookSchedule::eased(
            int("total_dx").unwrap_or(0).clamp(-20_000, 20_000) as i32,
            int("total_dy").unwrap_or(0).clamp(-20_000, 20_000) as i32,
            duration,
            ramp,
            8,
            max_step,
        )
    } else {
        let every = l
            .get("every_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(50)
            .clamp(10, 1_000);
        LookSchedule::constant(
            int("dx").unwrap_or(0) as i32,
            int("dy").unwrap_or(0) as i32,
            every,
            duration,
            max_step,
        )
    }
}

#[cfg(test)]
mod look_json_tests {
    use super::look_schedule_from_json;

    /// A walk's `look_during_hold` shape is honoured (a circle once round, back to the start),
    /// not read as a zero constant rate: the live cycle's first run sent no looks that way.
    #[test]
    fn a_look_shape_in_json_traces_the_shape() {
        let s = look_schedule_from_json(
            &serde_json::json!({ "shape": "circle", "radius": 250 }),
            3_000,
        );
        assert_eq!(s.total(), (0, 0));
        assert!(s.steps.len() > 100, "{}", s.steps.len());
        let eased = look_schedule_from_json(&serde_json::json!({ "total_dx": 700 }), 900);
        assert_eq!(eased.total(), (700, 0));
        let constant =
            look_schedule_from_json(&serde_json::json!({ "dx": 3, "every_ms": 50 }), 500);
        assert_eq!(constant.total(), (30, 0));
    }
}
