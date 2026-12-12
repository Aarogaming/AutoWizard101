//! Offline credential/config update contracts. No token is minted and no file is written.

#[path = "support/agent_credentials.rs"]
mod agent_credentials;

use agent_credentials::{parse_privilege, safe_secret_name, upsert_agent, CredentialPrivilege};
use serde_json::Value;

fn base_config() -> String {
    r#"{"schema_version":1,"bind_ip":"127.0.0.1","port":8765,"workspaces":["w101"],"agents":[]}"#
        .to_string()
}

fn digest(byte: &str) -> String {
    byte.repeat(64)
}

#[test]
fn privilege_words_are_least_privilege_and_fail_closed() {
    assert_eq!(
        parse_privilege("observe").ok(),
        Some(CredentialPrivilege::ObserveOnly)
    );
    assert_eq!(
        parse_privilege("propose").ok(),
        Some(CredentialPrivilege::ProposeCandidate)
    );
    assert_eq!(
        parse_privilege("guarded_actuate").ok(),
        Some(CredentialPrivilege::GuardedActuate)
    );
    assert!(parse_privilege("admin").is_err());
}

#[test]
fn secret_names_reject_traversal_and_ambiguous_ids() {
    assert_eq!(safe_secret_name("Codex").ok(), Some("codex".to_string()));
    assert_eq!(
        safe_secret_name("claude-code").ok(),
        Some("claude-code".to_string())
    );
    assert!(safe_secret_name("../etc").is_err());
    assert!(safe_secret_name("").is_err());
    assert!(safe_secret_name("a b").is_err());
}

#[test]
fn onboarding_adds_an_agent_and_preserves_config_fields() {
    let updated = upsert_agent(
        &base_config(),
        "codex",
        &digest("a"),
        CredentialPrivilege::ObserveOnly,
    )
    .expect("upsert");
    let parsed: Value = serde_json::from_str(&updated).expect("valid JSON");
    assert_eq!(parsed["port"], 8765);
    assert_eq!(parsed["workspaces"][0], "w101");
    assert_eq!(parsed["agents"][0]["agent_id"], "codex");
    assert_eq!(parsed["agents"][0]["privilege"], "ObserveOnly");
}

#[test]
fn re_minting_replaces_the_same_agent_without_duplicates() {
    let once = upsert_agent(
        &base_config(),
        "codex",
        &digest("a"),
        CredentialPrivilege::ObserveOnly,
    )
    .expect("first");
    let twice = upsert_agent(
        &once,
        "codex",
        &digest("b"),
        CredentialPrivilege::ProposeCandidate,
    )
    .expect("remint");
    let parsed: Value = serde_json::from_str(&twice).expect("valid JSON");
    assert_eq!(parsed["agents"].as_array().map(Vec::len), Some(1));
    assert_eq!(parsed["agents"][0]["privilege"], "ProposeCandidate");
    assert_ne!(
        parsed["agents"][0]["token_sha256_hex"]
            .as_str()
            .unwrap_or(""),
        digest("a")
    );
}

#[test]
fn public_bind_malformed_digest_and_bad_agents_are_refused() {
    let public = base_config().replace("127.0.0.1", "0.0.0.0");
    assert!(upsert_agent(
        &public,
        "codex",
        &digest("a"),
        CredentialPrivilege::ObserveOnly
    )
    .is_err());
    assert!(upsert_agent(
        &base_config(),
        "codex",
        "short",
        CredentialPrivilege::ObserveOnly
    )
    .is_err());
    assert!(upsert_agent(
        &base_config(),
        "../etc",
        &digest("a"),
        CredentialPrivilege::ObserveOnly
    )
    .is_err());
}
