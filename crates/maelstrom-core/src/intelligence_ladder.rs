#![forbid(unsafe_code)]
//! `intelligence_ladder`: 5-Tier "Compiled Intelligence" economic hierarchy (`PROP-ORGANELLE-01`)
//! routing tasks to the cheapest tier and tracking downward compilation from Tier 4 -> Tier 0.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.intelligence.tier-route",
        inputs: &["task", "truth-gate"],
        outputs: &["tier-choice", "promotion"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum IntelligenceTier {
    /// `< 0.1 ms`: PID, PackML, Simplex, OxiZ SMT invariants.
    Tier0Deterministic,
    /// `0.5 - 5 ms`: A*, polyanya, Causal DAG, MCTS, L*.
    Tier1SymbolicSearch,
    /// `0.1 - 2 ms`: Bandits, EnKF, CMA-ES, Tsetlin, SPC.
    Tier2Statistical,
    /// `2 - 15 ms`: OCR, RF-DETR, Policy-Value MLP, GNN, JEPA.
    Tier3CompactOrganelle,
    /// `1 - 3 s`: Local 3B-9B multimodal Operator SLM.
    Tier4SemanticSlm,
}

impl IntelligenceTier {
    pub const fn max_budget_ms(self) -> u64 {
        match self {
            Self::Tier0Deterministic => 1,
            Self::Tier1SymbolicSearch => 5,
            Self::Tier2Statistical => 2,
            Self::Tier3CompactOrganelle => 15,
            Self::Tier4SemanticSlm => 3000,
        }
    }
}

/// Selects the lowest-cost tier capable of handling the current task state.
pub fn route_intelligence_tier(
    has_verified_card: bool,
    has_dag_path: bool,
    uncertainty_high: bool,
    requires_open_vision: bool,
) -> IntelligenceTier {
    if has_verified_card && !uncertainty_high {
        IntelligenceTier::Tier0Deterministic
    } else if has_dag_path && !requires_open_vision {
        IntelligenceTier::Tier1SymbolicSearch
    } else if !requires_open_vision {
        IntelligenceTier::Tier2Statistical
    } else if !uncertainty_high {
        IntelligenceTier::Tier3CompactOrganelle
    } else {
        IntelligenceTier::Tier4SemanticSlm
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledIntelligencePromotion {
    pub capability_id: String,
    pub from_tier: IntelligenceTier,
    pub to_tier: IntelligenceTier,
    pub scorecard_passed: bool,
}

impl CompiledIntelligencePromotion {
    pub fn is_valid_downward_compile(&self) -> bool {
        self.scorecard_passed && self.to_tier < self.from_tier
    }
}

/// Bounded stateless utility roles permitted for untrusted AI models (`Sovereign Compound AI`
/// contract: models are never authoritative state stores or final verifiers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiUtilityRole {
    /// Generate candidate code, AST/patch diffs, or `CandidatePatchSet` scaffolding.
    Synthesize,
    /// Interpret noisy compiler JSON, logs, or spatial/watchdog anomalies into hypotheses.
    Diagnose,
    /// Provide trade-off analysis, A/B ranking, or architectural perspective.
    Compare,
    /// Translate natural-language intent into typed contracts at ingress / summarize verified state at egress.
    HumanEdge,
}

/// Deterministic invariant inputs checked when adjudicating an [`AiUtilityRole`] output.
///
/// Note: `reported_model_confidence` is captured solely for telemetry/calibration diagnostics and
/// is **intentionally ignored** during pass/fail adjudication because quantized SLMs/VLMs emit
/// miscalibrated high confidence on hallucinations.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TruthGateInput {
    pub role: AiUtilityRole,
    pub reported_model_confidence: f32,
    pub schema_valid: bool,
    pub checksum_verified: bool,
    pub conservation_bounds_ok: bool,
    pub cycle_breaker_clear: bool,
}

/// Pass/fail verdict produced exclusively from deterministic substrate checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TruthGateVerdict {
    AdmittedAsCandidate,
    RejectedSchemaInvalid,
    RejectedChecksumMismatch,
    RejectedConservationBounds,
    RejectedCycleBreakerHalt,
}

/// hot_path
///
/// Adjudicates an untrusted AI utility output strictly on deterministic substrate invariants,
/// never gating on `reported_model_confidence`.
#[inline]
#[must_use]
pub const fn adjudicate_ai_utility_output(input: &TruthGateInput) -> TruthGateVerdict {
    let _ignored_confidence = input.reported_model_confidence;
    if !input.cycle_breaker_clear {
        TruthGateVerdict::RejectedCycleBreakerHalt
    } else if !input.schema_valid {
        TruthGateVerdict::RejectedSchemaInvalid
    } else if !input.checksum_verified {
        TruthGateVerdict::RejectedChecksumMismatch
    } else if !input.conservation_bounds_ok {
        TruthGateVerdict::RejectedConservationBounds
    } else {
        TruthGateVerdict::AdmittedAsCandidate
    }
}

/// Guards KV-cache prefix immutability: the static zone legend and safety rules stay pinned at a
/// fixed 64-bit FNV-1a digest while per-tick state deltas are appended strictly at the suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixCacheGuard {
    pinned_prefix_hash: u64,
}

impl PrefixCacheGuard {
    /// Pins a static prompt prefix (legend + rules) by its deterministic FNV-1a 64-bit hash.
    #[must_use]
    pub fn pin(static_prefix: &str) -> Self {
        Self {
            pinned_prefix_hash: fnv1a64_pair(static_prefix.as_bytes(), b""),
        }
    }

    /// hot_path
    ///
    /// Verifies that `candidate_prefix` matches the pinned KV prefix (`0` allocations).
    #[inline]
    pub fn verify_prefix_unchanged(&self, candidate_prefix: &str) -> Result<u64, &'static str> {
        let h = fnv1a64_pair(candidate_prefix.as_bytes(), b"");
        if h != self.pinned_prefix_hash {
            return Err("kv_prefix_cache_mutated");
        }
        Ok(h)
    }
}

/// Fixed-capacity (`32` slots, zero-heap) deterministic cycle breaker hashing
/// `(diagnostic_code, target_span)` on every self-healing / escalation iteration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticCycleBreaker {
    seen_hashes: [u64; 32],
    len: usize,
    cursor: usize,
}

impl Default for DiagnosticCycleBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagnosticCycleBreaker {
    /// Creates an empty 32-slot cycle-breaker ring on the stack.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            seen_hashes: [0u64; 32],
            len: 0,
            cursor: 0,
        }
    }

    /// hot_path
    ///
    /// Records `(diagnostic_code, target_span)` and returns `Err(hash)` immediately if that exact
    /// failed diagnostic target was already attempted in the active repair window.
    #[inline]
    pub fn record_or_halt(&mut self, diagnostic_code: &str, target_span: &str) -> Result<u64, u64> {
        let hash = fnv1a64_pair(diagnostic_code.as_bytes(), target_span.as_bytes());
        let mut i = 0usize;
        while i < self.len {
            if self.seen_hashes[i] == hash {
                return Err(hash);
            }
            i += 1;
        }
        self.seen_hashes[self.cursor] = hash;
        self.cursor = (self.cursor + 1) & 31;
        if self.len < 32 {
            self.len += 1;
        }
        Ok(hash)
    }

    /// Resets the cycle-breaker window after a verified clean commit.
    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
        self.cursor = 0;
    }
}

/// hot_path
#[inline]
const fn fnv1a64_pair(a: &[u8], b: &[u8]) -> u64 {
    // Standard 64-bit FNV-1a offset basis and prime.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0usize;
    while i < a.len() {
        h ^= a[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h ^= 0xff;
    h = h.wrapping_mul(0x0100_0000_01b3);
    let mut j = 0usize;
    while j < b.len() {
        h ^= b[j] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        j += 1;
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intelligence_ladder_routes_cheapest_tier_and_validates_downward_compile() {
        assert_eq!(
            route_intelligence_tier(true, true, false, false),
            IntelligenceTier::Tier0Deterministic
        );
        assert_eq!(
            route_intelligence_tier(false, true, false, false),
            IntelligenceTier::Tier1SymbolicSearch
        );
        assert_eq!(
            route_intelligence_tier(false, false, true, true),
            IntelligenceTier::Tier4SemanticSlm
        );

        let promo = CompiledIntelligencePromotion {
            capability_id: "mc.dismiss_modal".into(),
            from_tier: IntelligenceTier::Tier4SemanticSlm,
            to_tier: IntelligenceTier::Tier0Deterministic,
            scorecard_passed: true,
        };
        assert!(promo.is_valid_downward_compile());

        // Never gate on model confidence scores: 0.999 confidence with invalid schema is rejected,
        // while 0.01 confidence passing deterministic invariants is admitted as Candidate.
        assert_eq!(
            adjudicate_ai_utility_output(&TruthGateInput {
                role: AiUtilityRole::Synthesize,
                reported_model_confidence: 0.999,
                schema_valid: false,
                checksum_verified: true,
                conservation_bounds_ok: true,
                cycle_breaker_clear: true,
            }),
            TruthGateVerdict::RejectedSchemaInvalid
        );
        assert_eq!(
            adjudicate_ai_utility_output(&TruthGateInput {
                role: AiUtilityRole::Diagnose,
                reported_model_confidence: 0.01,
                schema_valid: true,
                checksum_verified: true,
                conservation_bounds_ok: true,
                cycle_breaker_clear: true,
            }),
            TruthGateVerdict::AdmittedAsCandidate
        );

        // KV PrefixCache immutability guard + DiagnosticCycleBreaker
        let prefix_guard = PrefixCacheGuard::pin("ZONE_LEGEND_V1:ROWS_0_63");
        assert!(prefix_guard
            .verify_prefix_unchanged("ZONE_LEGEND_V1:ROWS_0_63")
            .is_ok());
        assert!(prefix_guard
            .verify_prefix_unchanged("MUTATED_PREFIX")
            .is_err());

        let mut breaker = DiagnosticCycleBreaker::new();
        assert!(breaker.record_or_halt("E0308", "src/nav.rs:42").is_ok());
        assert!(breaker.record_or_halt("E0599", "src/nav.rs:88").is_ok());
        assert!(breaker.record_or_halt("E0308", "src/nav.rs:42").is_err());
    }
}
