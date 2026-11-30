#![forbid(unsafe_code)]
//! `intelligence_ladder`: 5-Tier "Compiled Intelligence" economic hierarchy (`PROP-ORGANELLE-01`)
//! routing tasks to the cheapest tier and tracking downward compilation from Tier 4 -> Tier 0.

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
    }
}
