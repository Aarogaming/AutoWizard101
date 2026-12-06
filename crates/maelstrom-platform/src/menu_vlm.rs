//! Read-only local visual transcription. Images and requests are bounded, and the endpoint
//! is fixed to loopback. A transcription is an observation candidate, never an input.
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
    let request = serde_json::to_vec(
        &json!({"model":model,"stream":false,"keep_alive":0,"prompt":format!("Transcribe each of the {count} button labels in the image from left to right. Copy the visible text literally. Return null for blank, obscured, or unreadable text. Do not infer a missing label from its neighbors."),"format":{"type":"object","required":["labels"],"properties":{"labels":{"type":"array","minItems":count,"maxItems":count,"items":{"type":["string","null"]}}}},"images":[base64(&png(pixels,w,h)?)],"options":{"temperature":0,"num_predict":128}}),
    )?;
    let addr = SocketAddr::from(([127, 0, 0, 1], 11434));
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
    server: &mut maelstrom_platform::data_server::MaelstromDataServer,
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
