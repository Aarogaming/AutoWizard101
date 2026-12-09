//! `local_inference_transport`: bounded loopback/private-LAN OpenAI-compatible inference
//! transport for the Studio Steward (`PROP-STUDIO-STEWARD-01`, `PROP-VIBE-COMPILER-DIALOGUE-01`).
//!
//! Owns request construction, egress enforcement and bounded response parsing. It never opens a
//! process, installs a daemon, calls a public WAN endpoint, or grants actuation authority. All
//! results are advisory `Candidate` input for `steward_provider::validate_and_clamp_steward_job_card`.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use maelstrom_core::privacy_gate::{is_egress_permitted, EgressPolicy};

/// This module's registry, stacked into the platform data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inference.local-chat",
        inputs: &["endpoint-spec", "system-prompt", "gbnf-grammar"],
        outputs: &["advisory-inference-reply"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Maximum accepted inference reply body (64 KiB), excluding the HTTP header.
pub const MAX_INFERENCE_BODY_BYTES: usize = 64 * 1024;

/// Explicit endpoint. No endpoint is contacted until `post_chat` is called with an owner-visible
/// request; `LocalOnly` blocks anything outside loopback or private LAN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInferenceEndpoint {
    pub endpoint_id: String,
    /// Host literal, e.g. `127.0.0.1` or `192.168.1.20`. Never a domain that may resolve to WAN.
    pub host: String,
    pub port: u16,
    pub path: String,
    pub model: String,
    pub egress_policy: EgressPolicy,
}

impl LocalInferenceEndpoint {
    /// Validates the endpoint without any network access.
    pub fn validate(&self) -> Result<SocketAddr, String> {
        if self.endpoint_id.trim().is_empty() || self.model.trim().is_empty() {
            return Err("endpoint id and model required".into());
        }
        if self.port == 0 || !self.path.starts_with('/') {
            return Err("invalid port or path".into());
        }
        if self.host.parse::<std::net::IpAddr>().is_err() {
            return Err("host must be a literal IP, not a domain".into());
        }
        if !is_egress_permitted(self.egress_policy, &self.host) {
            return Err("endpoint violates egress policy".into());
        }
        (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|_| "endpoint resolution failed".to_string())?
            .next()
            .ok_or_else(|| "no endpoint address".to_string())
    }
}

/// Bounded chat-completion request. `response_format` may carry a GBNF grammar for llama.cpp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInferenceRequest {
    pub endpoint: LocalInferenceEndpoint,
    pub system: String,
    pub prompt: String,
    pub gbnf_grammar: Option<String>,
    pub timeout_ms: u64,
}

/// Raw parsed reply. The caller must clamp this into a `Candidate` Steward proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInferenceReply {
    pub endpoint_id: String,
    pub http_status: u16,
    pub content: String,
}

/// Builds the OpenAI-compatible JSON body without constructing a service or doing IO.
#[must_use]
pub fn build_request_body(req: &LocalInferenceRequest) -> String {
    let mut messages = serde_json::json!([
        {"role": "system", "content": req.system},
        {"role": "user", "content": req.prompt}
    ]);
    let mut body = serde_json::json!({
        "model": req.endpoint.model,
        "messages": messages,
        "stream": false,
        "temperature": 0,
    });
    if let Some(grammar) = &req.gbnf_grammar {
        body["response_format"] = serde_json::json!({
            "type": "grammar",
            "grammar": grammar,
        });
    }
    // `messages` is moved into `body`; keep the binding used to avoid a dead-code warning in
    // builds where json! expands differently.
    let _ = &mut messages;
    serde_json::to_string(&body).unwrap_or_else(|_| String::from("{}"))
}

/// Parses a bounded HTTP/1.0 or HTTP/1.1 reply and extracts `choices[0].message.content`.
pub fn parse_reply(endpoint_id: &str, raw: &[u8]) -> Result<LocalInferenceReply, String> {
    if raw.len() > MAX_INFERENCE_BODY_BYTES + 8192 {
        return Err("oversized inference reply".into());
    }
    let text = std::str::from_utf8(raw).map_err(|_| "inference reply not UTF-8".to_string())?;
    let (header, body) = text.split_once("\r\n\r\n").ok_or("invalid HTTP reply")?;
    let status = header
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("missing HTTP status")?;
    if status != 200 {
        return Ok(LocalInferenceReply {
            endpoint_id: endpoint_id.to_string(),
            http_status: status,
            content: String::new(),
        });
    }
    if body.len() > MAX_INFERENCE_BODY_BYTES {
        return Err("oversized inference body".into());
    }
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("invalid inference JSON: {e}"))?;
    let content = value["choices"][0]["message"]["content"]
        .as_str()
        .ok_or("missing inference content")?
        .to_string();
    Ok(LocalInferenceReply {
        endpoint_id: endpoint_id.to_string(),
        http_status: status,
        content,
    })
}

fn has_complete_reply(raw: &[u8]) -> bool {
    let has_header = raw.windows(4).any(|w| w == b"\r\n\r\n");
    let body_len = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| raw.len().saturating_sub(i + 4))
        .unwrap_or(0);
    has_header && body_len > 0 && body_len <= MAX_INFERENCE_BODY_BYTES
}

/// Sends one bounded POST to an explicit loopback/private-LAN endpoint. The caller owns the
/// endpoint selection; this function refuses any endpoint failing `LocalOnly`.
pub fn post_chat(req: &LocalInferenceRequest) -> Result<LocalInferenceReply, String> {
    let addr = req.endpoint.validate()?;
    let timeout = Duration::from_millis(req.timeout_ms.clamp(1, 30_000));
    let body = build_request_body(req);
    let mut conn = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("inference connect failed: {e}"))?;
    conn.set_write_timeout(Some(timeout))
        .map_err(|e| format!("inference write timeout: {e}"))?;
    conn.set_read_timeout(Some(timeout))
        .map_err(|e| format!("inference read timeout: {e}"))?;
    write!(
        conn,
        "POST {} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        req.endpoint.path,
        body.len()
    )
    .map_err(|e| format!("inference header write failed: {e}"))?;
    conn.write_all(body.as_bytes())
        .map_err(|e| format!("inference body write failed: {e}"))?;
    let mut raw = Vec::new();
    let read = conn
        .take((MAX_INFERENCE_BODY_BYTES + 8192) as u64)
        .read_to_end(&mut raw);
    match read {
        Ok(_) => {}
        // HTTP/1.0 `Connection: close` on Windows can surface a peer-reset after the full body.
        // A complete reply with a closing delimiter is still usable; truncated replies are not.
        Err(_e) if has_complete_reply(&raw) => {}
        Err(e) => return Err(format!("inference read failed: {e}")),
    }
    parse_reply(&req.endpoint.endpoint_id, &raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn endpoint(port: u16) -> LocalInferenceEndpoint {
        LocalInferenceEndpoint {
            endpoint_id: "local-test".into(),
            host: "127.0.0.1".into(),
            port,
            path: "/v1/chat/completions".into(),
            model: "test-model".into(),
            egress_policy: EgressPolicy::LocalOnly,
        }
    }

    #[test]
    fn rejects_public_and_domain_endpoints() {
        let mut public = endpoint(8000);
        public.host = "8.8.8.8".into();
        assert!(public.validate().is_err());
        let mut domain = endpoint(8000);
        domain.host = "api.example.com".into();
        assert!(domain.validate().is_err());
        assert!(endpoint(0).validate().is_err());
    }

    #[test]
    fn builds_grammar_body_and_parses_reply() {
        let req = LocalInferenceRequest {
            endpoint: endpoint(11434),
            system: "sys".into(),
            prompt: "prompt".into(),
            gbnf_grammar: Some("root ::= \"x\"".into()),
            timeout_ms: 100,
        };
        let body = build_request_body(&req);
        assert!(body.contains("grammar"));
        let raw = b"HTTP/1.0 200 OK\r\nContent-Length: 45\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"ok\"}}]}";
        let reply = parse_reply("local-test", raw).expect("parse");
        assert_eq!(reply.content, "ok");
        let denied = b"HTTP/1.0 403 Forbidden\r\n\r\nno";
        assert_eq!(
            parse_reply("local-test", denied)
                .expect("parse")
                .http_status,
            403
        );
    }

    #[test]
    fn posts_to_loopback_mock_without_external_service() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("addr").port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut header = Vec::new();
            let mut byte = [0u8; 1];
            while !header.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).expect("header byte");
                header.push(byte[0]);
            }
            let body = br#"{"choices":[{"message":{"content":"candidate"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .expect("header");
            stream.write_all(body).expect("body");
            stream.flush().expect("flush");
            std::thread::sleep(std::time::Duration::from_millis(20));
        });
        let req = LocalInferenceRequest {
            endpoint: endpoint(port),
            system: "sys".into(),
            prompt: "prompt".into(),
            gbnf_grammar: None,
            timeout_ms: 2_000,
        };
        let reply = post_chat(&req).expect("loopback post");
        assert_eq!(reply.content, "candidate");
        server.join().expect("server thread");
    }
}
