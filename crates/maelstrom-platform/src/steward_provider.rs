//! `steward_provider`: Provider-agnostic Studio AI Steward router, egress/VRAM policy gate,
//! refusal-trap detector, and `Candidate`-only proposal envelope (`PROP-STUDIO-STEWARD-01`).
//!
//! # Safety & Architectural Invariants
//! 1. **Never in the 60 Hz Reflex Loop:** Steward endpoints are consulted exclusively for
//!    asynchronous Studio authoring, plain-English fault explanation, replay tagging, and
//!    threshold tuning suggestions.
//! 2. **`Candidate`-Only Output Ceiling:** [`StewardProposal`] carries no OS input verbs and is
//!    permanently stamped `proposal_status = "Candidate"`. Live `Play` executes only `Verified`
//!    bindings (`3` consecutive fresh-frame passes in `Calibrate` or explicit operator promotion).
//! 3. **Egress & VRAM Isolation:** Under [`EgressPolicy::LocalOnly`], public WAN endpoints
//!    ([`StewardLocality::RemoteService`]) are blocked fail-closed while `SameHost` (`127.0.0.1`)
//!    and private LAN / Tailscale `RemoteHost` nodes are permitted. When `SameHost` GPU headroom
//!    is below `game_reserved_vram_mib + estimated_vram_mib`, routing automatically shifts to an
//!    eligible LAN `RemoteHost` or deterministic local heuristics.
//! 4. **Refusal-Trap Immunity:** [`detect_refusal_trap`] intercepts HTTP `400`/`403` content blocks
//!    and moralizing prose refusals (e.g. combat terms like `"attack"` / `"kill boss"`) before JSON
//!    parsing so refusal prose never crashes or loops the Studio drawer.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use maelstrom_core::privacy_gate::EgressPolicy;
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_platform::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.studio.steward_provider",
        inputs: &[
            "endpoint-list",
            "egress-policy",
            "vram-budget",
            "attempt-seq",
        ],
        outputs: &["steward-route-decision", "steward-candidate-proposal"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.privacy.egress"],
};

/// Deployment locality of an OpenAI-compatible or local inference endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StewardLocality {
    /// Loopback inference server (`127.0.0.1` / `::1`) sharing CPU/GPU with the game.
    SameHost,
    /// Private LAN or Tailscale/WireGuard workstation (`10.*`, `192.168.*`, `172.16-31.*`, `100.64-127.*`).
    RemoteHost,
    /// Public WAN cloud API requiring explicit [`EgressPolicy::RedactedSummary`] or higher.
    RemoteService,
}

/// Configured intelligence endpoint candidate for the Studio Steward.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntelligenceEndpointSpec {
    /// Stable identifier (e.g., `"local-ollama-qwen"`, `"lan-rig-vllm"`, `"cloud-gemini"`).
    pub endpoint_id: String,
    /// Declared locality class.
    pub locality: StewardLocality,
    /// Base HTTP/HTTPS URL.
    pub base_url: String,
    /// Literal host IPv4 address (or `"127.0.0.1"` / `"wan"`) used for deterministic egress checks.
    pub host_ip: String,
    /// Model identifier requested on the endpoint.
    pub model_name: String,
    /// Estimated VRAM footprint (MiB) if `locality == StewardLocality::SameHost`.
    pub estimated_vram_mib: u64,
}

/// Bounded Studio authoring tasks the Steward is permitted to assist with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StewardTaskKind {
    /// Explain a validation error, stall bundle, or Markov fault trajectory in plain English.
    ExplainFault,
    /// Draft a `CandidatePatchSet` for a card, routine graph, or ROI anchor.
    DraftCardPatch,
    /// Suggest updated numeric thresholds from a replay comparison.
    TuneThresholds,
    /// Tag and summarize interesting spans in a recorded replay.
    TagReplaySpan,
    /// Cluster low-confidence perception crops for 1-click operator labeling.
    TriageEvidenceBatch,
}

/// Numbered Studio context snapshot attached to a Steward request so stale replies are dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StewardContextSnapshot {
    /// Monotonically increasing request sequence number owned by the Studio drawer.
    pub attempt_seq: u64,
    /// Active workspace game slug.
    pub game_slug: String,
    /// Hex representation of the current [`maelstrom_core::markov_troubleshooter::CanonicalStateKey`].
    pub active_state_key_hex: String,
    /// Short summary of the latest fault or user question.
    pub recent_fault_summary: String,
    /// Replay span IDs pinned into the Think-Space drawer.
    pub pinned_span_ids: Vec<u64>,
}

/// Validated `Candidate`-only Steward output envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StewardProposal {
    /// Sequence number matching [`StewardContextSnapshot::attempt_seq`].
    pub attempt_seq: u64,
    /// Endpoint that produced the proposal (or `"deterministic-local-fallback"`).
    pub endpoint_id: String,
    /// Locality of the selected endpoint.
    pub locality: StewardLocality,
    /// Hard-clamped status string (`"Candidate"`).
    pub proposal_status: String,
    /// Authoring task category.
    pub kind: StewardTaskKind,
    /// Human-readable explanation shown in the Studio `Ctrl+K` drawer.
    pub rationale: String,
    /// Optional serialized `CandidatePatchSet` JSON for preview/diffing.
    pub candidate_patch_json: Option<String>,
}

impl StewardProposal {
    /// Constructs a proposal whose `proposal_status` is unconditionally clamped to `"Candidate"`.
    #[must_use]
    pub fn new_candidate(
        attempt_seq: u64,
        endpoint_id: impl Into<String>,
        locality: StewardLocality,
        kind: StewardTaskKind,
        rationale: impl Into<String>,
        candidate_patch_json: Option<String>,
    ) -> Self {
        Self {
            attempt_seq,
            endpoint_id: endpoint_id.into(),
            locality,
            proposal_status: String::from("Candidate"),
            kind,
            rationale: rationale.into(),
            candidate_patch_json,
        }
    }
}

/// Classification of an upstream LLM safety-filter block or moralizing refusal on game terminology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusalTrapReport {
    /// HTTP status returned by the endpoint (`200`, `400`, `403`, etc.).
    pub http_status: u16,
    /// Matched refusal signature explaining why JSON parsing was bypassed.
    pub matched_signature: String,
}

/// Detects safety-filter refusals triggered by benign game combat vocabulary (`"kill boss"`,
/// `"attack"`, `"shoot"`, `"execute card"`) before attempting JSON schema deserialization.
#[must_use]
pub fn detect_refusal_trap(http_status: u16, raw_response: &str) -> Option<RefusalTrapReport> {
    let lower = raw_response.trim().to_ascii_lowercase();
    if matches!(http_status, 400 | 403)
        && (lower.contains("content_filter")
            || lower.contains("safety")
            || lower.contains("policy"))
    {
        return Some(RefusalTrapReport {
            http_status,
            matched_signature: format!("http_{http_status}_content_filter"),
        });
    }

    // If response starts with a JSON object/array, do not false-positive on valid structured payloads.
    if lower.starts_with('{') || lower.starts_with('[') {
        return None;
    }

    const PROSE_REFUSALS: &[&str] = &[
        "i cannot assist with",
        "i can't assist with",
        "i'm unable to help with",
        "violates our usage policy",
        "harmful or violent",
        "as an ai, i cannot",
    ];
    for sig in PROSE_REFUSALS {
        if lower.contains(sig) {
            return Some(RefusalTrapReport {
                http_status,
                matched_signature: String::from(*sig),
            });
        }
    }
    None
}

/// Returns `true` when `ip` is a loopback, RFC1918 private LAN, or Tailscale CGNAT (`100.64.0.0/10`)
/// IPv4 address eligible for zero-WAN local/LAN routing under [`EgressPolicy::LocalOnly`].
#[must_use]
pub fn is_loopback_or_private_lan_ipv4(ip: &str) -> bool {
    let parts: Vec<u8> = ip
        .trim()
        .split('.')
        .filter_map(|p| p.parse::<u8>().ok())
        .collect();
    if parts.len() != 4 {
        return ip.trim() == "::1" || ip.trim().eq_ignore_ascii_case("localhost");
    }
    match (parts[0], parts[1]) {
        (127, _) | (10, _) | (192, 168) => true,
        (172, b) if (16..=31).contains(&b) => true,
        (100, b) if (64..=127).contains(&b) => true, // Tailscale / WireGuard CGNAT
        _ => false,
    }
}

/// Routing outcome selecting the safest eligible Steward endpoint or deterministic fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StewardRouteDecision {
    /// Selected a compliant endpoint that fits both egress and VRAM headroom constraints.
    Selected {
        /// Chosen endpoint ID.
        endpoint_id: String,
        /// Locality of the chosen endpoint.
        locality: StewardLocality,
    },
    /// No model endpoint satisfied egress + VRAM constraints; fell back to deterministic local rules.
    DeterministicLocalFallback {
        /// Reason model endpoints were skipped.
        reason: String,
    },
}

/// Selects the optimal Steward endpoint under `egress_policy` and live GPU VRAM headroom.
///
/// Priority order during live capture:
/// 1. Private LAN [`StewardLocality::RemoteHost`] (zero local GPU/CPU contention + zero public WAN egress).
/// 2. Loopback [`StewardLocality::SameHost`] when `available_vram_mib >= game_reserved_vram_mib + estimated_vram_mib`.
/// 3. [`StewardLocality::RemoteService`] **only** when `egress_policy != EgressPolicy::LocalOnly`.
#[must_use]
pub fn route_steward_endpoint(
    endpoints: &[IntelligenceEndpointSpec],
    egress_policy: EgressPolicy,
    available_vram_mib: u64,
    game_reserved_vram_mib: u64,
) -> StewardRouteDecision {
    // Pass 1: Prefer verified private-LAN / Tailscale `RemoteHost` (zero local VRAM impact).
    for ep in endpoints {
        if ep.locality == StewardLocality::RemoteHost
            && is_loopback_or_private_lan_ipv4(&ep.host_ip)
        {
            return StewardRouteDecision::Selected {
                endpoint_id: ep.endpoint_id.clone(),
                locality: StewardLocality::RemoteHost,
            };
        }
    }

    // Pass 2: `SameHost` loopback if VRAM headroom suffices.
    for ep in endpoints {
        if ep.locality == StewardLocality::SameHost && is_loopback_or_private_lan_ipv4(&ep.host_ip)
        {
            let needed = game_reserved_vram_mib.saturating_add(ep.estimated_vram_mib);
            if available_vram_mib >= needed {
                return StewardRouteDecision::Selected {
                    endpoint_id: ep.endpoint_id.clone(),
                    locality: StewardLocality::SameHost,
                };
            }
        }
    }

    // Pass 3: `RemoteService` only when operator explicitly opened egress beyond `LocalOnly`.
    if egress_policy != EgressPolicy::LocalOnly {
        for ep in endpoints {
            if ep.locality == StewardLocality::RemoteService {
                return StewardRouteDecision::Selected {
                    endpoint_id: ep.endpoint_id.clone(),
                    locality: StewardLocality::RemoteService,
                };
            }
        }
    }

    StewardRouteDecision::DeterministicLocalFallback {
        reason: String::from(
            "no endpoint satisfied EgressPolicy and SameHost VRAM headroom; using local deterministic explainer",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steward_router_enforces_local_only_egress_vram_headroom_and_catches_refusal_traps() {
        let same_host = IntelligenceEndpointSpec {
            endpoint_id: "local-ollama".into(),
            locality: StewardLocality::SameHost,
            base_url: "http://127.0.0.1:11434/v1".into(),
            host_ip: "127.0.0.1".into(),
            model_name: "qwen3.5:9b".into(),
            estimated_vram_mib: 6_500,
        };
        let lan_host = IntelligenceEndpointSpec {
            endpoint_id: "lan-workstation".into(),
            locality: StewardLocality::RemoteHost,
            base_url: "http://100.88.12.4:8000/v1".into(),
            host_ip: "100.88.12.4".into(),
            model_name: "qwen-coder-32b".into(),
            estimated_vram_mib: 20_000,
        };
        let cloud_wan = IntelligenceEndpointSpec {
            endpoint_id: "wan-cloud".into(),
            locality: StewardLocality::RemoteService,
            base_url: "https://api.example.com/v1".into(),
            host_ip: "203.0.113.10".into(),
            model_name: "cloud-pro".into(),
            estimated_vram_mib: 0,
        };

        // 1. Under tight VRAM (4 GiB free, 3 GiB reserved for game) + LocalOnly:
        //    SameHost (6.5 GiB) + Cloud WAN are skipped; Tailscale LAN RemoteHost wins!
        let r1 = route_steward_endpoint(
            &[same_host.clone(), lan_host, cloud_wan.clone()],
            EgressPolicy::LocalOnly,
            4_096,
            3_072,
        );
        assert_eq!(
            r1,
            StewardRouteDecision::Selected {
                endpoint_id: "lan-workstation".into(),
                locality: StewardLocality::RemoteHost,
            }
        );

        // 2. Without LAN host and tight VRAM under LocalOnly -> deterministic fallback (Cloud WAN blocked!).
        let r2 = route_steward_endpoint(
            &[same_host.clone(), cloud_wan],
            EgressPolicy::LocalOnly,
            4_096,
            3_072,
        );
        assert!(matches!(
            r2,
            StewardRouteDecision::DeterministicLocalFallback { .. }
        ));

        // 3. With ample VRAM (12 GiB free), SameHost loopback is selected cleanly.
        let r3 = route_steward_endpoint(&[same_host], EgressPolicy::LocalOnly, 12_288, 3_072);
        assert_eq!(
            r3,
            StewardRouteDecision::Selected {
                endpoint_id: "local-ollama".into(),
                locality: StewardLocality::SameHost,
            }
        );

        // 4. Refusal-trap detector intercepts prose moralizing on game combat terminology,
        //    while allowing valid JSON proposals through untouched.
        let trap = detect_refusal_trap(
            200,
            "I cannot assist with instructions to attack or kill targets.",
        )
        .expect("catch prose refusal");
        assert_eq!(trap.matched_signature, "i cannot assist with");
        assert!(detect_refusal_trap(200, r#"{"rationale":"Increase pip threshold"}"#).is_none());

        let prop = StewardProposal::new_candidate(
            7,
            "local-ollama",
            StewardLocality::SameHost,
            StewardTaskKind::ExplainFault,
            "Health orb occluded by chat panel",
            None,
        );
        assert_eq!(prop.proposal_status, "Candidate");
    }
}
