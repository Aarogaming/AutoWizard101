//! `maelstrom-agent-bridge`: host-side authenticated loopback MCP bridge.
//!
//! This binary is intended to run in the owner's interactive session, next to the resident Rust
//! host. Restricted agent sessions submit one newline-delimited JSON request per loopback
//! connection; the bridge authenticates a bearer token, applies that agent's MCP privilege ceiling,
//! and dispatches the tool through `MaelstromMcpServer` in the interactive session. It never opens
//! the host pipe from the agent session and never launches a process. No public wildcard bind is
//! accepted.

use maelstrom_platform::mcp_host::{tool_privilege, MaelstromMcpServer, McpToolPrivilege};
use maelstrom_platform::remote_gateway::{
    authorize_agent, parse_agent_bridge_config, AgentBridgeConfig, RemotePrivilegeCeiling,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

fn usage() -> String {
    String::from("usage: maelstrom-agent-bridge --config <PATH>")
}

fn mcp_ceiling(ceiling: RemotePrivilegeCeiling) -> McpToolPrivilege {
    match ceiling {
        RemotePrivilegeCeiling::ObserveOnly => McpToolPrivilege::Observe,
        RemotePrivilegeCeiling::ProposeCandidate => McpToolPrivilege::Propose,
        RemotePrivilegeCeiling::GuardedActuate => McpToolPrivilege::Actuate,
    }
}

fn server(config: &AgentBridgeConfig, ceiling: McpToolPrivilege) -> MaelstromMcpServer {
    MaelstromMcpServer::with_privilege_ceiling(
        config.workspaces.clone(),
        config.games_dir.clone(),
        config.replay_db.clone(),
        ceiling,
    )
}

/// Reloads the bridge config so a newly onboarded agent is usable without restarting the
/// listener. A malformed config fails this connection closed; the previous config is never reused.
fn reload_bridge(
    config_path: &str,
) -> Result<
    (
        AgentBridgeConfig,
        MaelstromMcpServer,
        MaelstromMcpServer,
        MaelstromMcpServer,
    ),
    String,
> {
    let text = std::fs::read_to_string(config_path)
        .map_err(|e| format!("read bridge config '{config_path}': {e}"))?;
    let config = parse_agent_bridge_config(&text)?;
    let observe = server(&config, McpToolPrivilege::Observe);
    let propose = server(&config, McpToolPrivilege::Propose);
    let actuate = server(&config, McpToolPrivilege::Actuate);
    Ok((config, observe, propose, actuate))
}

fn handle_line(
    line: &str,
    config: &AgentBridgeConfig,
    observe: &MaelstromMcpServer,
    propose: &MaelstromMcpServer,
    actuate: &MaelstromMcpServer,
) -> Value {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => {
            return json!({"schema_version":1,"ok":false,"error":{"code":-32700,"message":format!("invalid JSON: {err}")}})
        }
    };
    if request.get("schema_version").and_then(Value::as_u64) != Some(1) {
        return json!({"schema_version":1,"ok":false,"error":{"code":-32600,"message":"unsupported schema_version"}});
    }
    let agent_id = request
        .get("agent_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let token = request.get("token").and_then(Value::as_str).unwrap_or("");
    let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
    let ceiling = match authorize_agent(config, agent_id, token) {
        Ok(ceiling) => ceiling,
        Err(err) => {
            return json!({"schema_version":1,"ok":false,"error":{"code":-32001,"message":err}})
        }
    };
    let granted = mcp_ceiling(ceiling);
    let required = tool_privilege(tool);
    if required > granted {
        return json!({"schema_version":1,"ok":false,"error":{"code":-32002,"message":format!("tool '{tool}' requires {required:?}, agent ceiling is {granted:?}")}});
    }
    let chosen = match granted {
        McpToolPrivilege::Observe => observe,
        McpToolPrivilege::Propose => propose,
        McpToolPrivilege::Actuate => actuate,
    };
    let arguments = request
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match chosen.dispatch_tool_json(tool, arguments) {
        Ok(text) => {
            let result =
                serde_json::from_str::<Value>(&text).unwrap_or_else(|_| Value::String(text));
            json!({"schema_version":1,"ok":true,"agent_id":agent_id,"privilege":format!("{granted:?}"),"result":result})
        }
        Err((code, message)) => {
            json!({"schema_version":1,"ok":false,"error":{"code":code,"message":message}})
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 || args[0] != "--config" {
        eprintln!("{}", usage());
        std::process::exit(2);
    }
    let config_text = match std::fs::read_to_string(&args[1]) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("ERROR: read bridge config '{}': {err}", args[1]);
            std::process::exit(2);
        }
    };
    let config = match parse_agent_bridge_config(&config_text) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("ERROR: {err}");
            std::process::exit(2);
        }
    };
    let listener = match TcpListener::bind((config.bind_ip.as_str(), config.port)) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("ERROR: bind loopback bridge: {err}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "maelstrom-agent-bridge listening on {}:{} (loopback, no scheduler)",
        config.bind_ip, config.port
    );
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                eprintln!("bridge accept error: {err}");
                continue;
            }
        };
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        let reply = match reader.read_line(&mut line) {
            Ok(0) => continue,
            Ok(_) => match reload_bridge(&args[1]) {
                Ok((current, observe, propose, actuate)) => {
                    handle_line(line.trim(), &current, &observe, &propose, &actuate)
                }
                Err(err) => {
                    json!({"schema_version":1,"ok":false,"error":{"code":-32004,"message":err}})
                }
            },
            Err(err) => {
                json!({"schema_version":1,"ok":false,"error":{"code":-32003,"message":format!("read request: {err}")}})
            }
        };
        let mut encoded = reply.to_string();
        encoded.push('\n');
        if let Err(err) = stream.write_all(encoded.as_bytes()) {
            eprintln!("bridge write error: {err}");
        }
    }
}
