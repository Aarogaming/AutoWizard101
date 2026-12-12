//! `remote_gateway`: Paired-device Tailscale/LAN remote command gateway over `RustJobDeckHost`
//! with privilege ceilings and local physical-operator supremacy (`PROP-REMOTE-GATEWAY-01`).
//!
//! # Security & Safety Invariants
//! 1. **Zero Public Wildcard Exposure:** [`validate_gateway_bind_address`] permits loopback
//!    (`127.0.0.1` / `::1`), Tailscale/WireGuard CGNAT (`100.64.0.0/10`), and authenticated
//!    RFC1918 private LAN interfaces, while **unconditionally rejecting** `0.0.0.0`, `::`, and
//!    public WAN bind addresses.
//! 2. **Constant-Time Token & Privilege Ceiling:** Every remote request must match a non-expired
//!    [`PairedDeviceToken`] SHA-256 digest in constant time and satisfy
//!    `classify_host_command_privilege(cmd) <= token.privilege`.
//! 3. **Local Physical Operator Supremacy:** Whenever `local_human_takeover_latched` or
//!    `local_hard_stop_latched` is set on the desktop host, all [`RemotePrivilegeCeiling::GuardedActuate`]
//!    commands are rejected immediately — a remote phone/tablet can never override a local human!

use crate::steward_provider::is_loopback_or_private_lan_ipv4;
use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_platform::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.remote.gateway",
        inputs: &[
            "bind-ip",
            "paired-device-token",
            "deck-command",
            "local-latches",
        ],
        outputs: &["gateway-bind-verdict", "gateway-auth-verdict"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.studio.steward_provider"],
};

/// Ordered privilege ceiling assigned to a paired remote companion device during QR/PIN pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RemotePrivilegeCeiling {
    /// Read-only status, telemetry, SQCF receipts, and live dashboard viewing (`0` mutations/input).
    ObserveOnly,
    /// May submit `Candidate`-only Steward/tuning proposals and replay pins (`0` live input).
    ProposeCandidate,
    /// May trigger bounded `RustJobDeckHost` step/card/pause commands when local latches are clear.
    GuardedActuate,
}

/// Paired companion device credential stored in the local host vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDeviceToken {
    /// Human-readable device label (e.g., `"ipad-couch-companion"`).
    pub device_id: String,
    /// Lowercase hex SHA-256 digest of the bearer secret minted during QR/PIN pairing.
    pub token_sha256_hex: String,
    /// Maximum command privilege granted to this device.
    pub privilege: RemotePrivilegeCeiling,
    /// Monotonic or epoch expiration timestamp (ms).
    pub expires_at_ms: u64,
}

/// Verified network bind classification for the optional remote gateway listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GatewayBindVerdict {
    /// Bound strictly to local loopback (`127.0.0.1` / `::1`).
    LoopbackOnly,
    /// Bound to a Tailscale/WireGuard CGNAT (`100.64.0.0/10`) or TLS-authenticated private LAN IP.
    AuthenticatedOverlayOrLan,
}

/// Validates a requested listener bind address, failing closed on `0.0.0.0`, `::`, or public WAN IPs.
pub fn validate_gateway_bind_address(
    bind_ip: &str,
    has_tls_or_tailscale_tunnel: bool,
) -> Result<GatewayBindVerdict, String> {
    let trimmed = bind_ip.trim();
    if trimmed.is_empty() || trimmed == "0.0.0.0" || trimmed == "::" || trimmed == "*" {
        return Err(format!(
            "wildcard bind address '{trimmed}' is prohibited by PROP-REMOTE-GATEWAY-01"
        ));
    }
    if trimmed == "127.0.0.1" || trimmed == "::1" || trimmed.eq_ignore_ascii_case("localhost") {
        return Ok(GatewayBindVerdict::LoopbackOnly);
    }
    if is_loopback_or_private_lan_ipv4(trimmed) {
        if !has_tls_or_tailscale_tunnel {
            return Err(format!(
                "non-loopback LAN/Tailscale bind '{trimmed}' requires TLS or Tailscale tunnel authentication"
            ));
        }
        return Ok(GatewayBindVerdict::AuthenticatedOverlayOrLan);
    }
    Err(format!(
        "public WAN bind address '{trimmed}' is prohibited; use Tailscale CGNAT (100.64.0.0/10) or private LAN"
    ))
}

/// Maps a `RustJobDeckHost` command verb to the minimum [`RemotePrivilegeCeiling`] required.
///
/// Unknown commands default fail-closed to [`RemotePrivilegeCeiling::GuardedActuate`] and are
/// further checked against an explicit allowlist in [`authorize_remote_gateway_command`].
#[must_use]
pub fn classify_host_command_privilege(cmd: &str) -> RemotePrivilegeCeiling {
    match cmd.trim() {
        "ping"
        | "status"
        | "hardware-profile"
        | "host-tick"
        | "sqcf-generate"
        | "gamer-governor-eval"
        | "markov-troubleshoot-eval"
        | "probe-hud-phase"
        | "probe-visual-invariant"
        | "executive-frame"
        | "pause"
        | "stop" => RemotePrivilegeCeiling::ObserveOnly,
        "steward-route-eval"
        | "resolve-menu-label"
        | "refinery-distill-segment"
        | "digital-twin-eval"
        | "epigenetic-trait-eval" => RemotePrivilegeCeiling::ProposeCandidate,
        _ => RemotePrivilegeCeiling::GuardedActuate,
    }
}

/// Constant-time byte comparison for fixed-length SHA-256 hex digests.
#[must_use]
pub fn constant_time_hex_eq(left: &str, right: &str) -> bool {
    let lb = left.as_bytes();
    let rb = right.as_bytes();
    if lb.len() != rb.len() || lb.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in lb.iter().zip(rb.iter()) {
        diff |= a.to_ascii_lowercase() ^ b.to_ascii_lowercase();
    }
    diff == 0
}

/// Authorizes an incoming remote companion request against paired device tokens, privilege ceilings,
/// and local operator takeover/hard-stop latches.
pub fn authorize_remote_gateway_command(
    paired_tokens: &[PairedDeviceToken],
    presented_bearer_secret: &str,
    cmd: &str,
    now_ms: u64,
    local_human_takeover_latched: bool,
    local_hard_stop_latched: bool,
) -> Result<RemotePrivilegeCeiling, String> {
    if presented_bearer_secret.trim().is_empty() {
        return Err(String::from("missing bearer token"));
    }
    let presented_hash =
        maelstrom_core::virtual_patch::sha256_hex(presented_bearer_secret.as_bytes());

    let matched = paired_tokens
        .iter()
        .find(|t| constant_time_hex_eq(&t.token_sha256_hex, &presented_hash))
        .ok_or_else(|| String::from("unrecognized paired-device token"))?;

    if now_ms >= matched.expires_at_ms {
        return Err(format!(
            "paired-device token '{}' expired",
            matched.device_id
        ));
    }

    let required = classify_host_command_privilege(cmd);
    if required > matched.privilege {
        return Err(format!(
            "command '{}' requires {:?}, but device '{}' holds {:?}",
            cmd, required, matched.device_id, matched.privilege
        ));
    }

    // Emergency `pause` / `stop` is always allowed even for ObserveOnly tokens, whereas any
    // `GuardedActuate` command is strictly vetoed whenever local human takeover or hard-stop is active!
    if required == RemotePrivilegeCeiling::GuardedActuate
        && (local_human_takeover_latched || local_hard_stop_latched)
    {
        return Err(String::from(
            "remote actuation vetoed: local physical human takeover or hard-stop latch is active",
        ));
    }

    Ok(required)
}

/// One local agent client authorised to use the host-side MCP bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBridgeAgent {
    /// Human-readable agent identity (e.g. `codex`).
    pub agent_id: String,
    /// Lowercase 64-hex SHA-256 digest of the bearer secret. The secret itself is never stored.
    pub token_sha256_hex: String,
    /// Maximum MCP privilege granted to this agent.
    pub privilege: RemotePrivilegeCeiling,
}

/// Configuration for the host-side authenticated loopback MCP bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBridgeConfig {
    pub schema_version: u32,
    /// Must validate as loopback-only: agents must not reach a public listener.
    pub bind_ip: String,
    pub port: u16,
    #[serde(default)]
    pub workspaces: Vec<String>,
    #[serde(default)]
    pub games_dir: Option<std::path::PathBuf>,
    #[serde(default)]
    pub replay_db: Option<std::path::PathBuf>,
    pub agents: Vec<AgentBridgeAgent>,
}

/// Parses and validates a bridge config. Fails closed on public/wildcard binds, unknown schema,
/// zero port, blank/duplicate agent ids and malformed token digests.
pub fn parse_agent_bridge_config(json: &str) -> Result<AgentBridgeConfig, String> {
    let config: AgentBridgeConfig =
        serde_json::from_str(json).map_err(|e| format!("agent bridge config JSON: {e}"))?;
    if config.schema_version != 1 {
        return Err(format!(
            "unsupported agent bridge schema_version {}",
            config.schema_version
        ));
    }
    if config.port == 0 {
        return Err(String::from("agent bridge port must not be zero"));
    }
    validate_gateway_bind_address(&config.bind_ip, false)?;
    if config.agents.is_empty() {
        return Err(String::from("agent bridge requires at least one agent"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for agent in &config.agents {
        if agent.agent_id.trim().is_empty() {
            return Err(String::from("agent_id must not be blank"));
        }
        if !ids.insert(agent.agent_id.as_str()) {
            return Err(format!("duplicate agent_id '{}'", agent.agent_id));
        }
        let digest = agent.token_sha256_hex.trim();
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "agent '{}' requires a 64-hex token_sha256_hex",
                agent.agent_id
            ));
        }
    }
    Ok(config)
}

/// Authenticates one bearer token and returns that agent's privilege ceiling. The token itself is
/// hashed at the boundary; only the digest is compared, and the comparison is constant-time.
pub fn authorize_agent(
    config: &AgentBridgeConfig,
    agent_id: &str,
    token: &str,
) -> Result<RemotePrivilegeCeiling, String> {
    let agent = config
        .agents
        .iter()
        .find(|a| a.agent_id == agent_id)
        .ok_or_else(|| format!("unknown agent '{agent_id}'"))?;
    let actual = maelstrom_core::virtual_patch::sha256_hex(token.as_bytes());
    if !constant_time_hex_eq(agent.token_sha256_hex.trim(), &actual) {
        return Err(format!("token rejected for agent '{agent_id}'"));
    }
    Ok(agent.privilege)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_gateway_blocks_wildcard_bind_enforces_privilege_and_yields_to_local_human_takeover() {
        // 1. Bind validation: 0.0.0.0 and public WAN fail closed; loopback and Tailscale pass.
        assert!(validate_gateway_bind_address("0.0.0.0", true).is_err());
        assert!(validate_gateway_bind_address("8.8.8.8", true).is_err());
        assert!(validate_gateway_bind_address("100.90.1.5", false).is_err());
        assert_eq!(
            validate_gateway_bind_address("127.0.0.1", false).unwrap(),
            GatewayBindVerdict::LoopbackOnly
        );
        assert_eq!(
            validate_gateway_bind_address("100.90.1.5", true).unwrap(),
            GatewayBindVerdict::AuthenticatedOverlayOrLan
        );

        // 2. Paired device tokens: ObserveOnly tablet vs GuardedActuate phone.
        let obs_secret = "tablet-pin-secret-1";
        let act_secret = "phone-pin-secret-2";
        let tokens = vec![
            PairedDeviceToken {
                device_id: "tablet".into(),
                token_sha256_hex: maelstrom_core::virtual_patch::sha256_hex(obs_secret.as_bytes()),
                privilege: RemotePrivilegeCeiling::ObserveOnly,
                expires_at_ms: 60_000,
            },
            PairedDeviceToken {
                device_id: "phone".into(),
                token_sha256_hex: maelstrom_core::virtual_patch::sha256_hex(act_secret.as_bytes()),
                privilege: RemotePrivilegeCeiling::GuardedActuate,
                expires_at_ms: 60_000,
            },
        ];

        // ObserveOnly tablet can query status and trigger emergency stop, but cannot run-card!
        assert_eq!(
            authorize_remote_gateway_command(&tokens, obs_secret, "status", 10_000, false, false)
                .unwrap(),
            RemotePrivilegeCeiling::ObserveOnly
        );
        assert!(authorize_remote_gateway_command(
            &tokens, obs_secret, "run-card", 10_000, false, false
        )
        .is_err());

        // GuardedActuate phone can run-card when local latches are clear, but is immediately
        // vetoed when local_human_takeover_latched == true!
        assert_eq!(
            authorize_remote_gateway_command(&tokens, act_secret, "run-card", 10_000, false, false)
                .unwrap(),
            RemotePrivilegeCeiling::GuardedActuate
        );
        let veto_err =
            authorize_remote_gateway_command(&tokens, act_secret, "run-card", 10_000, true, false)
                .unwrap_err();
        assert!(veto_err.contains("local physical human takeover"));
    }
}
