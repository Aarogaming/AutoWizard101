//! Read-only local visual transcription. Images and requests are bounded, and the endpoint
//! is fixed to loopback. A transcription is an observation candidate, never an input.
//!
//! Registered as `platform.vision.menu-transcribe` so the data service can route to it; the
//! only side effect is one bounded HTTP request to a model the user runs on this machine.
use maelstrom_core::data_service::{CallSpec, Capability, CapabilityProvider, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.menu-transcribe",
        inputs: &["bgra-region", "model-name", "control-count"],
        outputs: &["menu-labels"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Local Ollama-style endpoint (`127.0.0.1:11434`); the model is the user's own process.
pub const LOCAL_MODEL_ENDPOINT: std::net::SocketAddr =
    std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 11434);

/// Contract of `platform.vision.menu-transcribe`.
pub struct TranscribeMenu;

/// A BGRA region and how many controls to read from it.
pub struct MenuRegion<'a> {
    /// Model name the loopback endpoint should run.
    pub model: &'a str,
    /// Tightly packed BGRA pixels.
    pub pixels: &'a [u8],
    /// Region width in pixels.
    pub width: u32,
    /// Region height in pixels.
    pub height: u32,
    /// Number of controls to transcribe, left to right.
    pub count: usize,
}

impl Capability for TranscribeMenu {
    const ID: &'static str = "platform.vision.menu-transcribe";
    type Request<'a> = (std::net::SocketAddr, MenuRegion<'a>);
    type Response = std::result::Result<Labels, String>;
}

/// Answers [`TranscribeMenu`] with [`transcribe_at`].
pub struct LoopbackTranscriber;

impl CapabilityProvider<TranscribeMenu> for LoopbackTranscriber {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(
        &self,
        (addr, r): (std::net::SocketAddr, MenuRegion<'_>),
    ) -> std::result::Result<Labels, String> {
        transcribe_at(addr, r.model, r.pixels, r.width, r.height, r.count)
            .map_err(|e| e.to_string())
    }
}
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    error::Error,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};
use windows::{
    Graphics::Imaging::{BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat},
    Storage::Streams::{DataReader, InMemoryRandomAccessStream},
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
#[derive(Serialize, Deserialize, Debug)]
/// Transcribed button labels in visual order; `None` marks a blank or unreadable control.
pub struct Labels {
    pub labels: Vec<Option<String>>,
}

fn png(pixels: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    if w == 0
        || h == 0
        || w as u64 * h as u64 > 1_200_000
        || pixels.len() as u64 != 4 * w as u64 * h as u64
    {
        return Err("invalid region".into());
    }
    let stream = InMemoryRandomAccessStream::new()?;
    let enc = BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, &stream)?.get()?;
    enc.SetPixelData(
        BitmapPixelFormat::Bgra8,
        BitmapAlphaMode::Ignore,
        w,
        h,
        96.,
        96.,
        pixels,
    )?;
    enc.FlushAsync()?.get()?;
    let size = u32::try_from(stream.Size()?)?;
    let rd = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    if rd.LoadAsync(size)?.get()? != size {
        return Err("incomplete image".into());
    }
    let mut bytes = vec![0; size as usize];
    rd.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn base64(data: &[u8]) -> String {
    let abc = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let bits = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() {
                abc[((bits >> (18 - i * 6)) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Transcribe a row of controls in visual order, without revealing the sought label.
pub fn transcribe(model: &str, pixels: &[u8], w: u32, h: u32, count: usize) -> Result<Labels> {
    transcribe_at(LOCAL_MODEL_ENDPOINT, model, pixels, w, h, count)
}

/// [`transcribe`] against an explicit endpoint; refuses anything but loopback, which is also what
/// lets tests stand up a fake model on an ephemeral port.
pub fn transcribe_at(
    addr: SocketAddr,
    model: &str,
    pixels: &[u8],
    w: u32,
    h: u32,
    count: usize,
) -> Result<Labels> {
    if !addr.ip().is_loopback() || count == 0 || count > 32 {
        return Err("endpoint must be loopback and count 1..=32".into());
    }
    let request = serde_json::to_vec(
        &json!({"model":model,"stream":false,"keep_alive":0,"prompt":format!("Transcribe each of the {count} button labels in the image from left to right. Copy the visible text literally. Return null for blank, obscured, or unreadable text. Do not infer a missing label from its neighbors."),"format":{"type":"object","required":["labels"],"properties":{"labels":{"type":"array","minItems":count,"maxItems":count,"items":{"type":["string","null"]}}}},"images":[base64(&png(pixels,w,h)?)],"options":{"temperature":0,"num_predict":128}}),
    )?;
    let mut conn = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    conn.set_write_timeout(Some(Duration::from_secs(4)))?;
    conn.set_read_timeout(Some(Duration::from_secs(30)))?;
    write!(conn,"POST /api/generate HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",request.len())?;
    conn.write_all(&request)?;
    let mut response = Vec::new();
    conn.take(65537).read_to_end(&mut response)?;
    if response.len() > 65536 {
        return Err("oversized inference reply".into());
    }
    let raw = std::str::from_utf8(&response)?;
    let (header, body) = raw.split_once("\r\n\r\n").ok_or("invalid HTTP reply")?;
    if header
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        != Some("200")
    {
        return Err(format!("provider failed: {}", header.lines().next().unwrap_or("")).into());
    }
    let outer: serde_json::Value = serde_json::from_str(body)?;
    if outer["done"] != true {
        return Err("incomplete generation".into());
    }
    let labels: Labels =
        serde_json::from_str(outer["response"].as_str().ok_or("missing inference")?)?;
    if labels.labels.len() != count
        || labels
            .labels
            .iter()
            .flatten()
            .any(|s| s.len() > 100 || s.chars().any(char::is_control))
    {
        return Err("invalid label sequence".into());
    }
    Ok(labels)
}
/// Locate a requested transcription only when it belongs to one nonblank control
/// in the current frame. This is a candidate observation, not dispatch authority.
pub fn unique_candidate(
    wanted: &str,
    labels: &[Option<String>],
    blank: &[bool],
    faces: &[maelstrom_reflex::menu_controls::ControlFace],
    stale: bool,
) -> Option<[usize; 4]> {
    if stale || labels.len() != blank.len() || labels.len() != faces.len() {
        return None;
    }
    let mut matches = labels
        .iter()
        .zip(blank)
        .zip(faces)
        .filter(|((label, empty), _)| {
            !**empty
                && label
                    .as_deref()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case(wanted))
        });
    let (_, f) = matches.next()?;
    matches
        .next()
        .is_none()
        .then_some([f.left, f.top, f.right, f.bottom])
}

/// Publish only if the installed context schema preserves the complete observation.
/// Missing schema has no subscriber side effects.
pub fn publish_advisory(
    server: &mut crate::data_server::MaelstromDataServer,
    observation: &serde_json::Value,
) -> Result<bool> {
    use maelstrom_core::data_service::{ContextDomainState, DataTopic};
    let mut ctx = serde_json::to_value(server.categorized.context())?;
    ctx["menu_text_observation"] = observation.clone();
    if serde_json::to_value(serde_json::from_value::<ContextDomainState>(ctx.clone())?)?
        ["menu_text_observation"]
        != *observation
    {
        return Ok(false);
    }
    server.publish_domain_json_with_delivery(DataTopic::Context as u32, &ctx.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Serves one canned HTTP reply on an ephemeral loopback port and returns its address.
    fn fake_model(reply: &'static str) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                // Drain the whole request (headers plus Content-Length body) before replying;
                // closing with unread bytes would reset the connection under the client.
                let mut seen = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    let n = conn.read(&mut buf).unwrap_or(0);
                    seen.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&seen);
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let want = head
                            .lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if body.len() >= want {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let _ = conn.write_all(reply.as_bytes());
            }
        });
        addr
    }

    const OK: &str = "HTTP/1.0 200 OK\r\n\r\n{\"done\":true,\"response\":\"{\\\"labels\\\":[\\\"Resume Game\\\",null]}\"}";

    #[test]
    fn a_valid_reply_yields_labels_in_order_with_blanks_as_none() {
        let pixels = vec![255u8; 4 * 16 * 16];
        let labels = transcribe_at(fake_model(OK), "m", &pixels, 16, 16, 2).unwrap();
        assert_eq!(labels.labels, vec![Some("Resume Game".to_string()), None]);
    }

    #[test]
    fn wrong_counts_provider_errors_and_non_loopback_endpoints_are_refused() {
        let pixels = vec![255u8; 4 * 16 * 16];
        // The reply holds two labels but three were requested.
        assert!(transcribe_at(fake_model(OK), "m", &pixels, 16, 16, 3).is_err());
        let failed = "HTTP/1.0 500 Oops\r\n\r\n{}";
        assert!(transcribe_at(fake_model(failed), "m", &pixels, 16, 16, 2).is_err());
        let remote = SocketAddr::from(([192, 0, 2, 1], 11434));
        assert!(transcribe_at(remote, "m", &pixels, 16, 16, 2).is_err());
        assert!(transcribe_at(fake_model(OK), "m", &pixels, 16, 15, 2).is_err());
    }

    #[test]
    fn publish_advisory_round_trips_menu_text_observation_to_context_subscriber() {
        use maelstrom_core::data_service::{DataTopic, DataTopicMask};
        let mut server = crate::data_server::MaelstromDataServer::new("menu-vlm-test");
        let rx = server.subscribe_topics(DataTopicMask::from_topic(DataTopic::Context));
        let _initial = rx.recv().unwrap();

        let obs = serde_json::json!({
            "source": "offline-test",
            "labels": ["Resume Game", "Settings"],
            "stale": false,
            "may_dispatch": false,
        });
        assert!(publish_advisory(&mut server, &obs).unwrap());
        let msg = rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
        assert_eq!(msg.context.unwrap().menu_text_observation, Some(obs));
    }
}
