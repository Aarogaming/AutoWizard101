#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `markov_troubleshooter`: Zero-per-tick-allocation Quotiented Action-Conditioned Multi-Scale
//! Markov Graph (`QAM-Graph`) and Bellman Backward Absorbing-Fault Troubleshooter
//! (`PROP-GAMER-MARKOV-BRAIN-01`).
//!
//! Models gameplay and desktop automation as closed-loop industrial predictive maintenance:
//! 1. **State Quotienting (`CanonicalStateKey`):** Packs quantized vitals, polar threat octants,
//!    slip/efference flags, `RealityMode`, and `GamerFocusScratchpad` latches into a 64-bit key.
//! 2. **Online $O(1)$ Transition Learning:** Fixed-arena 24-byte [`MarkovTroubleEdge`]s update on
//!    every `ConfirmCheck`, decay non-stationary counts (`count -= count >> 7`) on phase shifts,
//!    and split bimodal outcomes into 2nd-order history keys $(S_{t-1}, a_{t-1}, S_t)$.
//! 3. **Backward Hazard Propagation ($H(S)$):** Runs `< 1 ms` Bellman dynamic programming over the
//!    reachable local subgraph to stain multi-step traps (greedy cast -> animation lock -> lethal
//!    slam) upstream, emitting [`TroubleshootingVerdict`] and crystallizing `N >= 20` safe edges
//!    into deterministic [`crate::ladder_logic::LadderRung`]s.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::gamer_cognition::RealityMode;
use crate::ladder_logic::{CompareOp, LadderCoil, LadderContact, LadderRung};
use crate::ternary_hdc::TernaryHv10k;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.planning.markov-troubleshooter",
        inputs: &[
            "canonical-state-key",
            "legal-affordance-ids",
            "observed-transition",
        ],
        outputs: &[
            "troubleshooting-verdict",
            "node-diagnostic",
            "crystallized-ladder-rung",
        ],
        subscribes: &[DataTopic::Context, DataTopic::Actions],
        publishes: &[DataTopic::Governance],
    }],
    calls: &["core.classify.ternary-hdc", "core.cognition.gamer-governor"],
};

/// Fixed arena capacity of sparse transition edges (`512 × 24 B = 12 KiB`, zero per-tick heap).
pub const MAX_MARKOV_EDGES: usize = 512;

/// Reserved affordance ID representing stochastic environment / opponent turns (*Wizard101*, dice).
pub const ENV_STOCHASTIC_AFFORDANCE_ID: u16 = 0xFFFE;

/// Canonical 64-bit Quotiented Trouble State Key (`PROP-GAMER-MARKOV-BRAIN-01`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct CanonicalStateKey(pub u64);

impl CanonicalStateKey {
    /// Packs quantized sensory/working-memory invariants into a 1st-order [`CanonicalStateKey`]:
    /// - `vital_trit` (`-1` critical, `0` caution, `+1` nominal)
    /// - `resource_trit` (`-1` starved, `0` low, `+1` ample)
    /// - `threat_octant` (`0..=7`, or `8` when no threat)
    /// - `slip_or_impeded` (`true` when efference discrepancy / ice slip active)
    /// - `reality_mode` (`EmbodiedAvatar | DiegeticInterface | DesktopMetaSpace`)
    /// - `scratchpad_latch_mask` (7-bit [`crate::gamer_cognition::GamerFocusScratchpad`] mask)
    /// - `domain_context_bits` (16-bit local phase/board-entropy bucket)
    #[must_use]
    pub const fn pack(
        vital_trit: i8,
        resource_trit: i8,
        threat_octant: u8,
        slip_or_impeded: bool,
        reality_mode: RealityMode,
        scratchpad_latch_mask: u8,
        domain_context_bits: u16,
    ) -> Self {
        let vc = if vital_trit < -1 {
            -1
        } else if vital_trit > 1 {
            1
        } else {
            vital_trit
        };
        let rc = if resource_trit < -1 {
            -1
        } else if resource_trit > 1 {
            1
        } else {
            resource_trit
        };
        let v_bits = (vc + 1) as u64; // 0..=2 (2 bits)
        let r_bits = (rc + 1) as u64; // 0..=2 (2 bits)
        let oct_bits = (if threat_octant > 8 { 8 } else { threat_octant }) as u64; // 4 bits
        let slip_bit = if slip_or_impeded { 1u64 } else { 0u64 }; // 1 bit
        let mode_bits = (reality_mode.to_bits() & 0x03) as u64; // 2 bits
        let latch_bits = (scratchpad_latch_mask & 0x7F) as u64; // 7 bits
        let ctx_bits = domain_context_bits as u64; // 16 bits

        let raw = v_bits
            | (r_bits << 2)
            | (oct_bits << 4)
            | (slip_bit << 8)
            | (mode_bits << 9)
            | (latch_bits << 11)
            | (ctx_bits << 18);
        Self(raw)
    }

    /// Derives a 2nd-order context-split state key binding `(prev_state, prev_affordance, cur_state)`
    /// via deterministic FNV-1a mixing (`bit 63 = 1` marks 2nd-order split states).
    #[must_use]
    pub const fn with_second_order_history(self, prev_state: Self, prev_affordance: u16) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        h = (h ^ prev_state.0).wrapping_mul(0x0100_0000_01b3);
        h = (h ^ (prev_affordance as u64)).wrapping_mul(0x0100_0000_01b3);
        h = (h ^ self.0).wrapping_mul(0x0100_0000_01b3);
        Self(h | (1u64 << 63))
    }
}

/// Compact 24-byte sparse action-conditioned Markov transition edge (`0` heap pointers).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkovTroubleEdge {
    /// Quotiented origin state $S$.
    pub from_state: CanonicalStateKey,
    /// Target state $S'$.
    pub to_state: CanonicalStateKey,
    /// Discrete legal affordance ID $a$ (or [`ENV_STOCHASTIC_AFFORDANCE_ID`]).
    pub affordance_id: u16,
    /// Decaying empirical transition count $N(S, a, S')$.
    pub obs_count: u16,
    /// EMA traversal duration in ticks (`TTF` horizon scaling).
    pub mean_ticks: u16,
    /// Fixed-point `Q0.16` (`0..=65535`) empirical pain/fault severity along this edge.
    pub immediate_pain_q16: u16,
    /// Fixed-point `Q0.16` (`0..=65535`) empirical sub-goal yield along this edge.
    pub immediate_award_q16: u16,
}

/// Per-node backward-propagated diagnostic summary over the local active horizon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeDiagnostic {
    /// Evaluated canonical state.
    pub state: CanonicalStateKey,
    /// Absorbing fault probability/severity `Q0.16` (`0` = safe, `65535` = certain fault).
    pub propagated_hazard_q16: u16,
    /// Absorbing sub-goal yield `Q0.16` (`65535` = certain objective advance).
    pub propagated_yield_q16: u16,
    /// Estimated ticks until critical fault under highest-likelihood drift.
    pub estimated_ttf_ticks: u16,
    /// Total outgoing observation count from `state` (low count => high epistemic uncertainty).
    pub total_visits: u32,
}

/// Decision & Predictive Veto verdict emitted to the PLC Arbiter and Studio Think-Space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TroubleshootingVerdict {
    /// Recommended lowest-hazard / highest-net-utility affordance ID.
    pub recommended_affordance: u16,
    /// Greedy affordance vetoed because backward propagation stained it with high impending hazard.
    pub vetoed_greedy_affordance: Option<u16>,
    /// Downstream absorbing fault state being avoided (for Think-Space 4-node fault chain UI).
    pub avoided_fault_state: Option<CanonicalStateKey>,
    /// Bellman backup depth evaluated (`1..=8`).
    pub lookahead_horizon_steps: u8,
    /// Propagated hazard `Q0.16` of the recommended affordance.
    pub recommended_hazard_q16: u16,
    /// Propagated hazard `Q0.16` of the vetoed greedy affordance (`0` if none vetoed).
    pub vetoed_hazard_q16: u16,
    /// Epistemic confidence `Q0.16` scaled by empirical visit counts.
    pub confidence_q16: u16,
}

/// Fixed-arena Quotiented Action-Conditioned Markov Troubleshooter (`0` per-tick heap allocations).
#[derive(Debug, Clone)]
pub struct MarkovTroubleshooter {
    edges: [MarkovTroubleEdge; MAX_MARKOV_EDGES],
    edge_len: usize,
    /// Hazard `Q0.16` ceiling above which a greedy affordance is vetoed (`default = 26_214` ~ `0.40`).
    pub hazard_veto_threshold_q16: u16,
    /// Discount factor $\gamma$ in `Q0.16` (`default = 58_982` ~ `0.90`).
    pub gamma_q16: u16,
}

impl Default for MarkovTroubleshooter {
    fn default() -> Self {
        Self {
            edges: [MarkovTroubleEdge::default(); MAX_MARKOV_EDGES],
            edge_len: 0,
            hazard_veto_threshold_q16: 26_214,
            gamma_q16: 58_982,
        }
    }
}

impl MarkovTroubleshooter {
    /// Creates an empty fixed-arena [`MarkovTroubleshooter`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of active directed edges currently stored in the fixed arena.
    #[must_use]
    pub const fn edge_count(&self) -> usize {
        self.edge_len
    }

    /// Read-only slice of active transition edges (used by Studio Think-Space causal graph view).
    #[must_use]
    pub fn active_edges(&self) -> &[MarkovTroubleEdge] {
        &self.edges[..self.edge_len]
    }

    /// Applies non-stationary phase-shift decay (`obs_count -= obs_count >> 7`, minimum `1`) across
    /// all edges when prediction surprise spikes (e.g., boss enters Phase 2).
    ///
    /// /// hot_path
    pub fn decay_for_phase_shift(&mut self) {
        for i in 0..self.edge_len {
            let c = self.edges[i].obs_count;
            if c > 1 {
                let delta = (c >> 7).max(1);
                self.edges[i].obs_count = c.saturating_sub(delta).max(1);
            }
        }
    }

    /// Records one observed `(from_state, affordance_id) -> to_state` transition in $O(N_{\text{arena}})$
    /// with zero heap allocation. Returns `true` if `(from_state, affordance_id)` exhibits bimodal
    /// pain-vs-award divergence (signaling callers to split 2nd-order history on that state).
    pub fn observe_transition(
        &mut self,
        from_state: CanonicalStateKey,
        affordance_id: u16,
        to_state: CanonicalStateKey,
        duration_ticks: u16,
        pain_q16: u16,
        award_q16: u16,
    ) -> bool {
        let mut matched_idx = None;
        for i in 0..self.edge_len {
            let e = &self.edges[i];
            if e.from_state == from_state
                && e.affordance_id == affordance_id
                && e.to_state == to_state
            {
                matched_idx = Some(i);
                break;
            }
        }

        if let Some(i) = matched_idx {
            let e = &mut self.edges[i];
            e.obs_count = e.obs_count.saturating_add(1);
            e.mean_ticks = ((u32::from(e.mean_ticks) * 3 + u32::from(duration_ticks.max(1))) / 4)
                .min(u32::from(u16::MAX)) as u16;
            e.immediate_pain_q16 = ((u32::from(e.immediate_pain_q16) * 3 + u32::from(pain_q16)) / 4)
                .min(u32::from(u16::MAX)) as u16;
            e.immediate_award_q16 = ((u32::from(e.immediate_award_q16) * 3 + u32::from(award_q16))
                / 4)
            .min(u32::from(u16::MAX)) as u16;
        } else {
            let fresh = MarkovTroubleEdge {
                from_state,
                to_state,
                affordance_id,
                obs_count: 1,
                mean_ticks: duration_ticks.max(1),
                immediate_pain_q16: pain_q16,
                immediate_award_q16: award_q16,
            };
            if self.edge_len < MAX_MARKOV_EDGES {
                self.edges[self.edge_len] = fresh;
                self.edge_len += 1;
            } else {
                // Evict lowest-observation edge to maintain strict fixed-arena bound.
                let mut victim = 0usize;
                let mut min_obs = u16::MAX;
                for (i, e) in self.edges.iter().enumerate() {
                    if e.obs_count < min_obs {
                        min_obs = e.obs_count;
                        victim = i;
                    }
                }
                self.edges[victim] = fresh;
            }
        }

        self.is_bimodal_action(from_state, affordance_id)
    }

    /// Returns `true` when `(from_state, affordance_id)` branches to both a low-pain/high-award
    /// outcome and a high-pain (`>= 32768`) outcome — the trigger for 2nd-order context splitting.
    #[must_use]
    pub fn is_bimodal_action(&self, from_state: CanonicalStateKey, affordance_id: u16) -> bool {
        let mut saw_safe_award = false;
        let mut saw_high_pain = false;
        for e in &self.edges[..self.edge_len] {
            if e.from_state == from_state && e.affordance_id == affordance_id {
                if e.immediate_pain_q16 >= 32_768 {
                    saw_high_pain = true;
                }
                if e.immediate_pain_q16 <= 8_192 && e.immediate_award_q16 >= 16_384 {
                    saw_safe_award = true;
                }
            }
        }
        saw_safe_award && saw_high_pain
    }

    /// Seeds a 1-count Dirichlet prior edge on an unvisited `unseen_state` when its [`TernaryHv10k`]
    /// multimodal signature matches an `archetype_hv` above `min_cosine_permille` (e.g. `400`).
    pub fn seed_hdc_prior_if_unvisited(
        &mut self,
        unseen_state: CanonicalStateKey,
        unseen_hv: &TernaryHv10k,
        archetype_hv: &TernaryHv10k,
        min_cosine_permille: i32,
        affordance_id: u16,
        predicted_target: CanonicalStateKey,
        prior_pain_q16: u16,
        prior_award_q16: u16,
    ) -> bool {
        let already_visited = self.edges[..self.edge_len]
            .iter()
            .any(|e| e.from_state == unseen_state && e.affordance_id == affordance_id);
        if already_visited {
            return false;
        }
        if unseen_hv.cosine_permille(archetype_hv) < min_cosine_permille {
            return false;
        }
        let _ = self.observe_transition(
            unseen_state,
            affordance_id,
            predicted_target,
            1,
            prior_pain_q16,
            prior_award_q16,
        );
        true
    }

    /// Recursive bounded-depth (`horizon <= 6`, zero heap!) Bellman backward hazard & yield evaluator:
    /// $$H(S, a) = \sum_{S'} P(S' \mid S, a) \left[ \text{Pain}(S, a, S') + \gamma \min_{a'} H(S', a') \right]$$
    fn state_min_hazard_and_yield(
        &self,
        state: CanonicalStateKey,
        depth_rem: u8,
    ) -> (u16, u16, Option<CanonicalStateKey>, u32) {
        if depth_rem == 0 {
            return (0, 0, None, 0);
        }

        // Gather distinct affordances observed out of `state` (up to 16 stack slots).
        let mut seen_aff = [0u16; 16];
        let mut aff_len = 0usize;
        let mut total_visits = 0u32;
        for e in &self.edges[..self.edge_len] {
            if e.from_state == state {
                total_visits = total_visits.saturating_add(u32::from(e.obs_count));
                if !seen_aff[..aff_len].contains(&e.affordance_id) && aff_len < 16 {
                    seen_aff[aff_len] = e.affordance_id;
                    aff_len += 1;
                }
            }
        }
        if aff_len == 0 {
            return (0, 0, None, 0);
        }

        let mut best_h = u16::MAX;
        let mut best_y = 0u16;
        let mut worst_fault = None;

        for &aff in &seen_aff[..aff_len] {
            let (h, y, fault, _) = self.action_expected_hazard_and_yield(state, aff, depth_rem);
            // Nature/opponent stochastic ticks cannot be "chosen away" — if present alone, propagate directly.
            if aff == ENV_STOCHASTIC_AFFORDANCE_ID && aff_len == 1 {
                return (h, y, fault, total_visits);
            }
            if h < best_h || (h == best_h && y > best_y) {
                best_h = h;
                best_y = y;
                worst_fault = fault;
            }
        }

        (
            if best_h == u16::MAX { 0 } else { best_h },
            best_y,
            worst_fault,
            total_visits,
        )
    }

    fn action_expected_hazard_and_yield(
        &self,
        state: CanonicalStateKey,
        affordance_id: u16,
        depth_rem: u8,
    ) -> (u16, u16, Option<CanonicalStateKey>, u32) {
        let mut denom = 0u64;
        let mut weighted_h = 0u64;
        let mut weighted_y = 0u64;
        let mut fault_target = None;
        let mut max_branch_h = 0u16;

        for e in &self.edges[..self.edge_len] {
            if e.from_state == state && e.affordance_id == affordance_id {
                let w = u64::from(e.obs_count.max(1));
                denom += w;
                let (next_h, next_y, child_fault, _) = if depth_rem > 1 && e.to_state != state {
                    self.state_min_hazard_and_yield(e.to_state, depth_rem - 1)
                } else {
                    (0, 0, None, 0)
                };
                let disc_next_h = (u64::from(self.gamma_q16) * u64::from(next_h)) >> 16;
                let disc_next_y = (u64::from(self.gamma_q16) * u64::from(next_y)) >> 16;
                let branch_h = (u64::from(e.immediate_pain_q16) + disc_next_h).min(65_535) as u16;
                let branch_y = (u64::from(e.immediate_award_q16) + disc_next_y).min(65_535) as u16;
                if branch_h > max_branch_h && branch_h >= self.hazard_veto_threshold_q16 {
                    max_branch_h = branch_h;
                    fault_target = child_fault.or(Some(e.to_state));
                }
                weighted_h += w * u64::from(branch_h);
                weighted_y += w * u64::from(branch_y);
            }
        }

        if denom == 0 {
            return (0, 0, None, 0);
        }
        (
            (weighted_h / denom).min(65_535) as u16,
            (weighted_y / denom).min(65_535) as u16,
            fault_target,
            denom.min(u64::from(u32::MAX)) as u32,
        )
    }

    /// Computes backward-propagated [`NodeDiagnostic`] for `state` over `horizon_steps` (`1..=6`).
    #[must_use]
    pub fn diagnose_node(&self, state: CanonicalStateKey, horizon_steps: u8) -> NodeDiagnostic {
        let depth = horizon_steps.clamp(1, 6);
        let (h, y, _, visits) = self.state_min_hazard_and_yield(state, depth);
        let ttf = if h >= 49_152 {
            1
        } else if h >= 26_214 {
            3
        } else {
            60
        };
        NodeDiagnostic {
            state,
            propagated_hazard_q16: h,
            propagated_yield_q16: y,
            estimated_ttf_ticks: ttf,
            total_visits: visits,
        }
    }

    /// Evaluates `legal_affordances` from `current_state` using backward hazard propagation over
    /// `horizon_steps` (`1..=6`) and `caution_threshold_scale` (from [`crate::gamer_cognition::GovernorFrame`]),
    /// vetoing any greedy high-yield action whose upstream-stained hazard exceeds the threshold.
    #[must_use]
    pub fn evaluate_verdict(
        &self,
        current_state: CanonicalStateKey,
        legal_affordances: &[u16],
        horizon_steps: u8,
        caution_threshold_scale: f32,
    ) -> Option<TroubleshootingVerdict> {
        if legal_affordances.is_empty() {
            return None;
        }
        let depth = horizon_steps.clamp(1, 6);
        let scale = caution_threshold_scale.clamp(0.5, 3.0);
        let eff_veto_thresh = ((self.hazard_veto_threshold_q16 as f32 / scale).round() as u32)
            .clamp(2_048, 60_000) as u16;

        let mut greedy_aff = legal_affordances[0];
        let mut greedy_yield = 0u16;
        let mut greedy_hazard = 0u16;
        let mut greedy_fault = None;

        let mut best_safe_aff = None;
        let mut best_safe_score = i64::MIN;
        let mut best_safe_h = u16::MAX;
        let mut best_safe_visits = 0u32;

        let mut lowest_h_aff = legal_affordances[0];
        let mut lowest_h = u16::MAX;
        let mut lowest_h_visits = 0u32;

        for &aff in legal_affordances {
            let (h, y, fault, visits) =
                self.action_expected_hazard_and_yield(current_state, aff, depth);
            if y > greedy_yield || (y == greedy_yield && h > greedy_hazard) {
                greedy_aff = aff;
                greedy_yield = y;
                greedy_hazard = h;
                greedy_fault = fault;
            }
            if h < lowest_h {
                lowest_h = h;
                lowest_h_aff = aff;
                lowest_h_visits = visits;
            }
            if h < eff_veto_thresh {
                let score = i64::from(y) * 2 - i64::from(h);
                if score > best_safe_score {
                    best_safe_score = score;
                    best_safe_aff = Some(aff);
                    best_safe_h = h;
                    best_safe_visits = visits;
                }
            }
        }

        let (chosen_aff, chosen_h, chosen_visits) = match best_safe_aff {
            Some(aff) => (aff, best_safe_h, best_safe_visits),
            None => (lowest_h_aff, lowest_h, lowest_h_visits),
        };

        let (vetoed_greedy_affordance, avoided_fault_state, vetoed_hazard_q16) =
            if greedy_aff != chosen_aff && greedy_hazard >= eff_veto_thresh {
                (Some(greedy_aff), greedy_fault, greedy_hazard)
            } else {
                (None, None, 0)
            };

        let confidence_q16 = ((chosen_visits.min(32) * 65_535) / 32) as u16;
        Some(TroubleshootingVerdict {
            recommended_affordance: chosen_aff,
            vetoed_greedy_affordance,
            avoided_fault_state,
            lookahead_horizon_steps: depth,
            recommended_hazard_q16: chosen_h,
            vetoed_hazard_q16,
            confidence_q16,
        })
    }

    /// Crystallizes a well-proven (`obs_count >= 20`, `propagated_hazard_q16 <= 4096`) Markov edge
    /// into a deterministic PLC [`LadderRung`] (`PROP-GAMER-MARKOV-BRAIN-01` §4).
    #[must_use]
    pub fn crystallize_proven_edge_to_rung(
        &self,
        state: CanonicalStateKey,
        affordance_id: u16,
        rung_index: usize,
    ) -> Option<LadderRung> {
        let mut total_obs = 0u32;
        for e in &self.edges[..self.edge_len] {
            if e.from_state == state && e.affordance_id == affordance_id {
                total_obs += u32::from(e.obs_count);
            }
        }
        if total_obs < 20 {
            return None;
        }
        let (h, y, _, _) = self.action_expected_hazard_and_yield(state, affordance_id, 4);
        if h > 4_096 || y < 8_192 {
            return None;
        }
        Some(LadderRung {
            rung_index,
            comment: format!(
                "Crystallized QAM-Graph edge state={:#x} -> affordance={} (obs={}, H={h}, Y={y})",
                state.0, affordance_id, total_obs
            ),
            contacts: vec![
                LadderContact::Xic {
                    tag: format!("STATE.KEY_{:016X}", state.0),
                },
                LadderContact::Compare {
                    tag: String::from("MARKOV.HAZARD_Q16"),
                    op: CompareOp::LessEqual,
                    threshold: 4_096.0,
                },
            ],
            coils: vec![LadderCoil::Ote {
                tag: format!("CMD.AFFORDANCE_{affordance_id}"),
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backward_hazard_propagation_vetoes_three_step_animation_lock_trap_and_crystallizes_safe_rung(
    ) {
        let mut qam = MarkovTroubleshooter::new();
        let s_calm = CanonicalStateKey::pack(1, 1, 0, false, RealityMode::EmbodiedAvatar, 0, 1);
        let s_anim_lock = CanonicalStateKey::pack(1, 1, 0, true, RealityMode::EmbodiedAvatar, 1, 2);
        let s_shield_broken =
            CanonicalStateKey::pack(0, 0, 0, true, RealityMode::EmbodiedAvatar, 1, 3);
        let s_lethal_slam =
            CanonicalStateKey::pack(-1, -1, 0, true, RealityMode::EmbodiedAvatar, 1, 4);
        let s_flank_safe =
            CanonicalStateKey::pack(1, 1, 2, false, RealityMode::EmbodiedAvatar, 0, 5);

        let a_heavy_cast = 10u16;
        let a_reposition_left = 20u16;
        let a_locked_wait = 30u16;

        // Greedy Heavy_Cast looks locally lucrative (+20000 award, 0 immediate pain!) at step 1,
        // YET locks the player into s_anim_lock -> s_shield_broken -> s_lethal_slam (60000 pain)!
        for _ in 0..8 {
            let _ = qam.observe_transition(s_calm, a_heavy_cast, s_anim_lock, 10, 0, 20_000);
            let _ =
                qam.observe_transition(s_anim_lock, a_locked_wait, s_shield_broken, 10, 5_000, 0);
            let _ = qam.observe_transition(
                s_shield_broken,
                ENV_STOCHASTIC_AFFORDANCE_ID,
                s_lethal_slam,
                5,
                62_000,
                0,
            );
        }

        // Safe Reposition_Left yields moderate +16000 award with 0 pain across 25 observations.
        for _ in 0..25 {
            let _ = qam.observe_transition(s_calm, a_reposition_left, s_flank_safe, 6, 0, 16_000);
        }

        let verdict = qam
            .evaluate_verdict(s_calm, &[a_heavy_cast, a_reposition_left], 4, 1.0)
            .expect("verdict");
        assert_eq!(
            verdict.recommended_affordance, a_reposition_left,
            "backward propagation must route around 3-step trap: {verdict:?}"
        );
        assert_eq!(verdict.vetoed_greedy_affordance, Some(a_heavy_cast));
        assert!(verdict.vetoed_hazard_q16 > 40_000, "{verdict:?}");
        assert!(verdict.avoided_fault_state.is_some());

        // Safe 25-count Reposition_Left crystallizes into a PLC LadderRung; trapped Heavy_Cast refuses!
        assert!(qam
            .crystallize_proven_edge_to_rung(s_calm, a_heavy_cast, 0)
            .is_none());
        let rung = qam
            .crystallize_proven_edge_to_rung(s_calm, a_reposition_left, 0)
            .expect("crystallize safe rung");
        assert_eq!(rung.contacts.len(), 2);

        // Bimodal 2nd-order split detection: Attack from s_flank_safe succeeds half, counter-stuns half.
        let _ = qam.observe_transition(s_flank_safe, 50, s_calm, 4, 0, 30_000);
        let bimodal = qam.observe_transition(s_flank_safe, 50, s_lethal_slam, 4, 55_000, 0);
        assert!(bimodal, "divergent pain/award must trigger 2nd-order split");
        let s2 = s_flank_safe.with_second_order_history(s_calm, a_reposition_left);
        assert_ne!(s2, s_flank_safe);
    }
}
