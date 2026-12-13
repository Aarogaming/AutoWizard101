//! Offline config and authentication contracts for the host-side agent MCP bridge.
//!
//! No listener is opened, no host pipe is contacted, and no agent is granted live access.

use maelstrom_platform::remote_gateway::{
    authorize_agent, parse_agent_bridge_config, RemotePrivilegeCeiling,
};

fn digest(secret: &str) -> String {
    maelstrom_core::virtual_patch::sha256_hex(secret.as_bytes())
}

fn config(bind: &str, privilege: &str) -> String {
    format!(
        r#"{{"schema_version":1,"bind_ip":"{bind}","port":8765,"workspaces":["w101"],"agents":[{{"agent_id":"codex","token_sha256_hex":"{}","privilege":"{privilege}"}}]}}"#,
        digest("test-secret")
    )
}

#[test]
fn loopback_config_parses_and_authenticates_the_right_agent() {
    let parsed = parse_agent_bridge_config(&config("127.0.0.1", "ObserveOnly"))
        .expect("valid loopback config");
    assert_eq!(parsed.port, 8765);
    assert_eq!(
        authorize_agent(&parsed, "codex", "test-secret").expect("valid token"),
        RemotePrivilegeCeiling::ObserveOnly
    );
    assert!(authorize_agent(&parsed, "codex", "wrong-secret").is_err());
    assert!(authorize_agent(&parsed, "unknown", "test-secret").is_err());
}

#[test]
fn wildcard_public_bind_and_zero_port_are_refused() {
    assert!(parse_agent_bridge_config(&config("0.0.0.0", "ObserveOnly")).is_err());
    assert!(parse_agent_bridge_config(&config("8.8.8.8", "ObserveOnly")).is_err());
    let _ = parse_agent_bridge_config(&config("127.0.0.1", "GuardedActuate"))
        .expect("loopback is allowed");
    let zero_port = config("127.0.0.1", "ObserveOnly").replace("\"port\":8765", "\"port\":0");
    assert!(parse_agent_bridge_config(&zero_port).is_err());
}

#[test]
fn duplicate_agents_and_malformed_digests_are_refused() {
    let duplicate = format!(
        r#"{{"schema_version":1,"bind_ip":"127.0.0.1","port":8765,"agents":[{{"agent_id":"a","token_sha256_hex":"{}","privilege":"ObserveOnly"}},{{"agent_id":"a","token_sha256_hex":"{}","privilege":"ProposeCandidate"}}]}}"#,
        digest("one"),
        digest("two")
    );
    assert!(parse_agent_bridge_config(&duplicate).is_err());

    let bad_digest =
        config("127.0.0.1", "ObserveOnly").replace(&digest("test-secret"), "not-a-digest");
    assert!(parse_agent_bridge_config(&bad_digest).is_err());
}

#[test]
fn privileges_are_ordered_from_observe_to_guarded_actuate() {
    assert!(RemotePrivilegeCeiling::ObserveOnly < RemotePrivilegeCeiling::ProposeCandidate);
    assert!(RemotePrivilegeCeiling::ProposeCandidate < RemotePrivilegeCeiling::GuardedActuate);
}
