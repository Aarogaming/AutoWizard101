//! Read-only Round Table adapter and native pane. No service launch, writes or approval.
//! The bootstrap injects request execution and time; this module never starts threads.
use serde::Deserialize;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

// Existing API pages cap at 128. Read 64 to keep a page below 2 MiB even for long entries.
const PAGE_SIZE: usize = 64;
const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_HEADER: usize = 8192;
// Retain at most 16 pages in memory; older history remains on the board.
const MAX_ENTRIES: usize = PAGE_SIZE * 16;
const IO_TIMEOUT: Duration = Duration::from_secs(3);

/// Explicit IPv4 loopback endpoint. No DNS, proxy, credentials, redirect or remote origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    port: u16,
}
impl Endpoint {
    /// Accept only the supported local board origin, with an explicit nonprivileged port.
    pub fn parse(input: &str) -> Result<Self, String> {
        let raw = input
            .strip_prefix("http://127.0.0.1:")
            .ok_or("Use http://127.0.0.1:PORT")?;
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Endpoint must contain only the loopback origin and port".into());
        }
        let port = raw.parse::<u16>().map_err(|_| "Invalid port")?;
        if port < 1024 {
            return Err("Use a port from 1024 through 65535".into());
        }
        Ok(Self { port })
    }
}

/// Token-free displayed entry; evidence is plain text, never automatically opened.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Entry {
    id: u64,
    actor: String,
    kind: String,
    text: String,
    evidence: String,
}
#[derive(Deserialize)]
struct Pagination {
    has_older: bool,
    older_cursor: Option<u64>,
}
// Unknown fields, including the bearer token, are ignored during deserialization.
// Never deserialize into Value, retain raw JSON, derive Debug, or log the response.
#[derive(Deserialize)]
struct RawPage {
    contract_version: u32,
    session_id: String,
    session_state: String,
    intake_open: bool,
    publication_hold: bool,
    model_dispatch: bool,
    entries: Vec<Entry>,
    pagination: Pagination,
}
/// Validated display data. No bearer token exists in this type.
#[derive(Clone)]
pub struct Page {
    session: String,
    captured_at: Option<Instant>,
    state: String,
    intake_open: bool,
    hold: bool,
    entries: Vec<Entry>,
    older: Option<u64>,
}
impl Page {
    fn decode(bytes: &[u8], before: Option<u64>) -> Result<Self, String> {
        if bytes.len() > MAX_BODY {
            return Err("Board response exceeds size limit".into());
        }
        // JSON errors can quote input. Return a fixed message, never parser context/token bytes.
        let raw: RawPage = serde_json::from_slice(bytes).map_err(|_| "Invalid board response")?;
        if raw.contract_version != 3 || raw.model_dispatch {
            return Err("Unsupported discussion service contract".into());
        }
        if raw.session_id.is_empty()
            || raw.session_id.len() > 256
            || !matches!(raw.session_state.as_str(), "open" | "paused" | "closed")
            || raw.entries.len() > PAGE_SIZE
        {
            return Err("Invalid session metadata or page size".into());
        }
        let mut ids = BTreeSet::new();
        let mut last = 0;
        for e in &raw.entries {
            if e.id == 0
                || e.id <= last
                || !ids.insert(e.id)
                || before.is_some_and(|b| e.id >= b)
                || e.actor.len() > 256
                || e.kind.len() > 128
                || e.text.chars().count() > 10000
                || e.evidence.chars().count() > 3000
            {
                return Err("Invalid or duplicate discussion entry".into());
            }
            last = e.id;
        }
        let older = if raw.pagination.has_older {
            let cursor = raw.pagination.older_cursor.ok_or("Missing older cursor")?;
            if Some(cursor) != raw.entries.first().map(|e| e.id)
                || before.is_some_and(|b| cursor >= b)
            {
                return Err("Invalid pagination cursor".into());
            }
            Some(cursor)
        } else {
            None
        };
        Ok(Self {
            session: raw.session_id,
            captured_at: None,
            state: raw.session_state,
            intake_open: raw.intake_open,
            hold: raw.publication_hold,
            entries: raw.entries,
            older,
        })
    }
}

/// Bounded GET adapter. Call off the UI thread using a bootstrap-owned executor.
/// `clock` is supplied by bootstrap; elapsed time bounds even a drip-fed response.
pub fn read_page(
    endpoint: Endpoint,
    before: Option<u64>,
    clock: fn() -> Instant,
) -> Result<Page, String> {
    let start = clock();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream =
        TcpStream::connect_timeout(&addr, IO_TIMEOUT).map_err(|_| "Board unavailable")?;
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .map_err(|_| "Cannot set read timeout")?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|_| "Cannot set write timeout")?;
    let query = before.map_or(String::new(), |id| format!("&before={id}"));
    let request = format!("GET /api/session?limit={PAGE_SIZE}{query} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", endpoint.port);
    stream
        .write_all(request.as_bytes())
        .map_err(|_| "Board request failed")?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let remaining = IO_TIMEOUT
            .checked_sub(clock().saturating_duration_since(start))
            .filter(|d| !d.is_zero())
            .ok_or("Board request timed out")?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|_| "Cannot set read timeout")?;
        let count = stream
            .read(&mut chunk)
            .map_err(|_| "Board read failed or timed out")?;
        if count == 0 {
            break;
        }
        if bytes.len() + count > MAX_BODY + MAX_HEADER {
            return Err("Board response exceeds size limit".into());
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    let mut page = decode_http(&bytes, before)?;
    page.captured_at = Some(clock());
    Ok(page)
}
fn decode_http(bytes: &[u8], before: Option<u64>) -> Result<Page, String> {
    let split = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("Invalid HTTP response")?;
    if split > MAX_HEADER {
        return Err("HTTP headers too large".into());
    }
    let header = std::str::from_utf8(&bytes[..split]).map_err(|_| "Invalid HTTP headers")?;
    let mut lines = header.split("\r\n");
    let status = lines.next().ok_or("Missing HTTP status")?;
    if !(status.starts_with("HTTP/1.0 200 ") || status.starts_with("HTTP/1.1 200 ")) {
        return Err("Board returned a non-success status; redirects are not followed".into());
    }
    let mut length = None;
    let mut json = false;
    for line in lines {
        let (key, value) = line.split_once(':').ok_or("Invalid HTTP header")?;
        if key.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err("Duplicate content length".into());
            }
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| "Invalid content length")?,
            );
        }
        if key.eq_ignore_ascii_case("transfer-encoding") {
            return Err("Unsupported transfer encoding".into());
        }
        if key.eq_ignore_ascii_case("content-type") {
            json = value.trim().split(';').next() == Some("application/json");
        }
    }
    let body = &bytes[split + 4..];
    if !json || length != Some(body.len()) {
        return Err("Invalid content type or incomplete body".into());
    }
    Page::decode(body, before)
}

/// One token-free page or a fixed, non-secret diagnostic.
pub type ReadResult = Result<Page, String>;
/// Single-result channel supplied by the bootstrap worker.
pub type ReadReceiver = Receiver<ReadResult>;
/// Bootstrap-owned single request execution. No worker starts in library code.
pub type Execute = fn(Endpoint, Option<u64>) -> Result<ReadReceiver, String>;
struct Pending {
    generation: u64,
    endpoint: Endpoint,
    before: Option<u64>,
    receiver: Receiver<Result<Page, String>>,
}
/// Native read-only discussion view. A pending request retains the only worker slot.
#[derive(Default)]
pub(crate) struct View {
    endpoint_text: String,
    generation: u64,
    exhausted: bool,
    executor: Option<Execute>,
    clock: Option<fn() -> Instant>,
    pending: Option<Pending>,
    page: Option<Page>,
    error: Option<String>,
    cached: bool,
}
impl View {
    pub(crate) fn configure(
        &mut self,
        endpoint: Option<String>,
        executor: Execute,
        clock: fn() -> Instant,
    ) {
        self.invalidate();
        self.endpoint_text = endpoint.unwrap_or_default();
        self.executor = Some(executor);
        self.clock = Some(clock);
    }
    fn invalidate(&mut self) {
        // Never wrap or reuse a request generation, even after repeated endpoint edits.
        match self.generation.checked_add(1) {
            Some(next) => self.generation = next,
            None => self.exhausted = true,
        }
        self.page = None;
        self.error = None;
        self.cached = false;
    }
    fn start(&mut self, before: Option<u64>) {
        if self.pending.is_some() {
            return;
        }
        let result = (|| {
            if self.exhausted {
                return Err("Request sequence exhausted".into());
            }
            self.generation = self
                .generation
                .checked_add(1)
                .ok_or("Request sequence exhausted")?;
            let endpoint = Endpoint::parse(&self.endpoint_text)?;
            let executor = self.executor.ok_or("No board reader configured")?;
            let receiver = executor(endpoint.clone(), before)?;
            self.pending = Some(Pending {
                generation: self.generation,
                endpoint,
                before,
                receiver,
            });
            self.cached = self.page.is_some();
            self.error = None;
            Ok::<(), String>(())
        })();
        if let Err(e) = result {
            self.error = Some(e);
        }
    }
    fn poll(&mut self) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let result = match pending.receiver.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Board reader exited".into()),
        };
        let Some(pending) = self.pending.take() else {
            return;
        };
        if self.exhausted
            || pending.generation != self.generation
            || Endpoint::parse(&self.endpoint_text).ok().as_ref() != Some(&pending.endpoint)
        {
            return;
        }
        self.apply(result, pending.before);
    }
    fn apply(&mut self, result: Result<Page, String>, before: Option<u64>) {
        let result = result.and_then(|mut page| {
            if before.is_some() {
                let old = self.page.as_ref().ok_or("No current page")?;
                if page.session != old.session {
                    return Err("Discussion changed; refresh to reset history".into());
                }
                if page.entries.len() + old.entries.len() > MAX_ENTRIES {
                    return Err(
                        "History display limit reached; retained history is unchanged".into(),
                    );
                }
                if page
                    .entries
                    .iter()
                    .any(|e| old.entries.iter().any(|o| o.id == e.id))
                {
                    return Err("Conflicting history page".into());
                }
                page.entries.extend(old.entries.clone());
            }
            Ok(page)
        });
        match result {
            Ok(page) => {
                self.page = Some(page);
                self.error = None;
                self.cached = false;
            }
            Err(e) => {
                self.error = Some(e);
                self.cached = self.page.is_some();
            }
        }
    }
    pub(crate) fn render(&mut self, ui: &mut egui::Ui) {
        self.poll();
        ui.heading("Round Table");
        ui.label("Global discussion · self-reported attribution · read-only");
        ui.label("Discussion does not grant claims, review acceptance or execution authority.");
        if ui.text_edit_singleline(&mut self.endpoint_text).changed() {
            self.invalidate();
        }
        ui.label("Local endpoint: http://127.0.0.1:PORT");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.pending.is_none(),
                    egui::Button::new("Connect / refresh"),
                )
                .clicked()
            {
                self.start(None);
            }
            let older = self.page.as_ref().and_then(|p| p.older);
            if ui
                .add_enabled(
                    self.pending.is_none() && older.is_some(),
                    egui::Button::new("Load older"),
                )
                .clicked()
            {
                self.start(older);
            }
        });
        if self.pending.is_some() {
            ui.label("Loading…");
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if self.cached {
            ui.label("Cached content — latest request has not succeeded");
        }
        if let Some(page) = &self.page {
            ui.label(format!(
                "{} · {} · {} entries",
                page.session,
                page.state,
                page.entries.len()
            ));
            ui.label(format!("Source: {}", self.endpoint_text));
            if let (Some(captured), Some(clock)) = (page.captured_at, self.clock) {
                ui.label(format!(
                    "Last page read {} seconds ago",
                    clock().saturating_duration_since(captured).as_secs()
                ));
            }
            ui.label(if page.hold {
                "Publication held; discussion remains readable"
            } else if page.intake_open {
                "Service intake open; this pane cannot contribute"
            } else {
                "Service intake paused or closed"
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                for entry in page.entries.iter().rev() {
                    ui.separator();
                    ui.strong(format!("#{} · {} · {}", entry.id, entry.actor, entry.kind));
                    ui.label(&entry.text);
                    if !entry.evidence.is_empty() {
                        ui.label(format!(
                            "Evidence reference (unverified): {}",
                            entry.evidence
                        ));
                    }
                }
            });
        } else if self.pending.is_none() {
            ui.label("Disconnected — enter a local endpoint and connect");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> serde_json::Value {
        serde_json::json!({"contract_version":3,"session_id":"fixture","session_state":"open","intake_open":true,"publication_hold":false,"model_dispatch":false,"token":"DO_NOT_RETAIN","entries":[{"id":2,"actor":"fixture","kind":"evidence","text":"plain <script>","evidence":"not a verified link"}],"pagination":{"has_older":true,"older_cursor":2}})
    }
    fn decode(v: &serde_json::Value, before: Option<u64>) -> Result<Page, String> {
        Page::decode(&serde_json::to_vec(v).unwrap(), before)
    }
    #[test]
    fn rejects_remote_ambiguous_and_privileged_endpoints() {
        for endpoint in [
            "https://127.0.0.1:31492",
            "http://localhost:31492",
            "http://127.0.0.1:80",
            "http://127.0.0.1:31492/",
            "http://127.0.0.1:31492@evil",
        ] {
            assert!(Endpoint::parse(endpoint).is_err());
        }
        assert!(Endpoint::parse("http://127.0.0.1:31492").is_ok());
    }
    #[test]
    fn token_is_not_part_of_display_state() {
        let p = decode(&fixture(), None).unwrap();
        assert_eq!(p.entries[0].text, "plain <script>");
        assert_eq!(p.session, "fixture");
    }
    #[test]
    fn rejects_version_dispatch_duplicate_and_bad_cursor() {
        let mut v = fixture();
        v["contract_version"] = 4.into();
        assert!(decode(&v, None).is_err());
        let mut v = fixture();
        v["model_dispatch"] = true.into();
        assert!(decode(&v, None).is_err());
        let mut v = fixture();
        let duplicate = v["entries"][0].clone();
        v["entries"].as_array_mut().unwrap().push(duplicate);
        assert!(decode(&v, None).is_err());
        let mut v = fixture();
        v["pagination"]["older_cursor"] = 3.into();
        assert!(decode(&v, None).is_err());
        assert!(decode(&fixture(), Some(2)).is_err());
    }
    #[test]
    fn errors_keep_truthfully_cached_content_and_session_rollover_fails() {
        let mut view = View {
            page: Some(decode(&fixture(), None).unwrap()),
            ..Default::default()
        };
        view.apply(Err("offline".into()), None);
        assert!(view.cached);
        assert!(view.page.is_some());
        let mut v = fixture();
        v["session_id"] = "other".into();
        v["entries"][0]["id"] = 1.into();
        v["pagination"]["older_cursor"] = 1.into();
        view.apply(decode(&v, Some(2)), Some(2));
        assert!(view.error.as_ref().unwrap().contains("changed"));
        assert_eq!(view.page.as_ref().unwrap().session, "fixture");
    }
    #[test]
    fn invalidation_discards_late_reply_and_does_not_open_second_slot() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let endpoint = Endpoint::parse("http://127.0.0.1:31492").unwrap();
        let mut view = View {
            endpoint_text: "http://127.0.0.1:31492".into(),
            pending: Some(Pending {
                generation: 0,
                endpoint,
                before: None,
                receiver: rx,
            }),
            ..Default::default()
        };
        view.invalidate();
        assert!(view.pending.is_some());
        tx.send(decode(&fixture(), None)).ok();
        view.poll();
        assert!(view.page.is_none());
        assert!(view.pending.is_none());
    }
    #[test]
    fn rejects_bad_http_redirect_truncation_and_transfer_encoding() {
        assert!(decode_http(b"HTTP/1.0 302 Found\r\nContent-Length: 0\r\n\r\n", None).is_err());
        assert!(decode_http(
            b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: 5\r\n\r\n{}",
            None
        )
        .is_err());
        assert!(decode_http(
            b"HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
            None
        )
        .is_err());
        assert!(Page::decode(&vec![0; MAX_BODY + 1], None).is_err());
    }
    #[test]
    fn older_pages_merge_only_within_the_same_session() {
        let mut view = View {
            page: Some(decode(&fixture(), None).unwrap()),
            ..Default::default()
        };
        let mut older = fixture();
        older["entries"][0]["id"] = 1.into();
        older["pagination"]["has_older"] = false.into();
        older["pagination"]["older_cursor"] = serde_json::Value::Null;
        view.apply(decode(&older, Some(2)), Some(2));
        assert!(view.error.is_none());
        assert_eq!(
            view.page
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .map(|e| e.id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(view.page.as_ref().unwrap().older.is_none());
    }
    #[test]
    fn sequence_exhaustion_refuses_execution() {
        let mut view = View {
            generation: u64::MAX,
            ..Default::default()
        };
        view.start(None);
        assert!(view.error.as_ref().unwrap().contains("exhausted"));
        assert!(view.pending.is_none());
    }
    #[test]
    fn headless_disconnected_pane_renders_without_game_or_browser() {
        let mut view = View::default();
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| view.render(ui));
        });
        assert!(view.pending.is_none());
    }
    #[test]
    fn valid_http_body_is_decoded_and_raw_token_is_discarded() {
        let body = serde_json::to_vec(&fixture()).unwrap();
        let mut bytes = format!("HTTP/1.0 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n\r\n",body.len()).into_bytes();
        bytes.extend(body);
        assert_eq!(decode_http(&bytes, None).unwrap().entries.len(), 1);
    }
    #[test]
    #[ignore = "Requires the explicitly restored local Round Table; read-only"]
    fn restored_board_all_pages_are_readable_through_native_adapter() {
        let endpoint = Endpoint::parse("http://127.0.0.1:31492").unwrap();
        let mut before = None;
        let mut ids = BTreeSet::new();
        for _ in 0..16 {
            let page = read_page(endpoint.clone(), before, Instant::now).unwrap();
            for entry in page.entries {
                assert!(ids.insert(entry.id));
            }
            match page.older {
                Some(cursor) => before = Some(cursor),
                None => {
                    assert!(!ids.is_empty());
                    println!("native adapter read {} unique retained entries", ids.len());
                    return;
                }
            }
        }
        panic!("Retained board exceeds the explicitly bounded integration probe");
    }
}
