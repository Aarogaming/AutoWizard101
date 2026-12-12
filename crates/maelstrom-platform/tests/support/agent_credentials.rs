//! Pure config-update helpers for onboarding additional local agents.
//!
//! Included by path from `maelstrom-agent-token` because `lib.rs` is owned by another active claim.
//! This file has no ambient RNG, filesystem, clock or network authority. Every input is injected and
//! every failure is a typed `Result`.

use serde_json::{json, Value};

/// Privilege to grant to a newly onboarded agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialPrivilege {
    ObserveOnly,
    ProposeCandidate,
    GuardedActuate,
}

impl CredentialPrivilege {
    /// Serde variant spelling used by `RemotePrivilegeCeiling` in the bridge config.
    #[must_use]
    pub const fn config_name(self) -> &'static str {
        match self {
            Self::ObserveOnly => "ObserveOnly",
            Self::ProposeCandidate => "ProposeCandidate",
            Self::GuardedActuate => "GuardedActuate",
        }
    }
}

/// Maps a CLI privilege word to a credential tier. Unknown words fail closed.
pub fn parse_privilege(word: &str) -> Result<CredentialPrivilege, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "observe" | "observe_only" => Ok(CredentialPrivilege::ObserveOnly),
        "propose" | "propose_candidate" => Ok(CredentialPrivilege::ProposeCandidate),
        "guarded_actuate" | "actuate" => Ok(CredentialPrivilege::GuardedActuate),
        _ => Err(format!("unknown privilege '{word}'")),
    }
}

/// Derives a safe secret filename from an agent id. Prevents traversal and ambiguous names.
pub fn safe_secret_name(agent_id: &str) -> Result<String, String> {
    let trimmed = agent_id.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(String::from("agent_id must be 1..=64 characters"));
    }
    let mut name = String::new();
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            name.push(ch.to_ascii_lowercase());
        } else if matches!(ch, '-' | '_') {
            name.push(ch);
        } else {
            return Err(format!("agent_id contains unsafe character '{ch}'"));
        }
    }
    if name.is_empty() {
        return Err(String::from(
            "agent_id must contain an alphanumeric character",
        ));
    }
    Ok(name)
}

fn is_loopback(bind: &str) -> bool {
    matches!(bind.trim(), "127.0.0.1" | "::1" | "localhost")
}

/// Validates a 64-hex SHA-256 digest.
fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Inserts or replaces one agent entry in an existing bridge config, preserving all other fields.
/// Fails closed on malformed config, public bind, bad digest or duplicate agent ids elsewhere.
pub fn upsert_agent(
    existing_json: &str,
    agent_id: &str,
    token_sha256_hex: &str,
    privilege: CredentialPrivilege,
) -> Result<String, String> {
    let mut config: Value =
        serde_json::from_str(existing_json).map_err(|e| format!("bridge config JSON: {e}"))?;
    let object = config
        .as_object_mut()
        .ok_or_else(|| String::from("bridge config must be a JSON object"))?;
    if object.get("schema_version").and_then(Value::as_u64) != Some(1) {
        return Err(String::from("unsupported bridge config schema_version"));
    }
    let bind = object
        .get("bind_ip")
        .and_then(Value::as_str)
        .ok_or_else(|| String::from("bridge config has no bind_ip"))?;
    if !is_loopback(bind) {
        return Err(String::from(
            "refusing to onboard an agent on a non-loopback bridge",
        ));
    }
    if !valid_digest(token_sha256_hex) {
        return Err(String::from("token digest must be 64 hex characters"));
    }
    let _ = safe_secret_name(agent_id)?;
    let agents = object
        .get_mut("agents")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| String::from("bridge config has no agents array"))?;
    agents.retain(|agent| {
        agent
            .get("agent_id")
            .and_then(Value::as_str)
            .map_or(true, |id| id != agent_id)
    });
    agents.push(json!({
        "agent_id": agent_id,
        "token_sha256_hex": token_sha256_hex,
        "privilege": privilege.config_name(),
    }));
    agents.sort_by(|left, right| {
        left.get("agent_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .cmp(
                right
                    .get("agent_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
    });
    serde_json::to_string_pretty(&config).map_err(|e| format!("serialise bridge config: {e}"))
}
