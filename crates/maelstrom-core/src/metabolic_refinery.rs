//! `metabolic_refinery`: Zero-Waste Circular Telemetry Distillation, Think-Space Pinned-Node GC
//! Immunity, Re-Entrant "Phantom Retina" Self-Awareness, Judea Pearl `do(Action)` Causal Lift
//! Filter, and Immunological VLM Antibody Bank (`PROP-METABOLIC-REFINERY-01`,
//! `PROP-UMWELT-VFS-CEREBELLUM-01`).
//!
//! # Lifecycle Contract
//! 1. **Single-Pass Fractional Distillation:** Before an expiring circular-buffer segment's raw
//!    frame bytes are reclaimed, [`distill_expired_ring_segments`] harvests 4 distinct learning
//!    signals in one linear pass:
//!    - Repeated causal transitions -> universal `/cortex/universal/` equivalence candidates;
//!    - Zero-surprise cruising -> folded into Layer-0 Digital Twin reaction EWMA moments;
//!    - Pain / death / human-override spans -> DPO negative pairs & `FaultInjector` masks;
//!    - High background variance under stable actions -> foreground invariance pairs.
//! 2. **Think-Space Pin Immunity:** Any span marked `pinned == true` (by operator click or
//!    `ΔTwin` Socratic micro-pin) is immune to garbage collection (`0` bytes reclaimed).
//! 3. **Phantom Retina Re-Entrant Loop:** [`compute_phantom_retina_surprise`] compares Maelstrom's
//!    self-predicted next-frame luma hash & optical flow against the actual post-action frame in
//!    microseconds, surfacing hidden physics shifts (ice, stun, lag rubber-banding) immediately.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use crate::data_service::{CallSpec, ModuleRegistry};
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_core::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.telemetry.metabolic_refinery",
        inputs: &["expired-ring-segments", "reentrant-phantom-retina"],
        outputs: &["refinery-yield", "phantom-retina-surprise"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Operator- or surprise-pinned Think-Space node protected from circular-buffer eviction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkSpaceNode {
    /// Unique replay span identifier.
    pub span_id: u64,
    /// Hex representation of [`crate::markov_troubleshooter::CanonicalStateKey`].
    pub state_key_hex: String,
    /// When `true`, raw pixels and telemetry inside this span are immune to ring-buffer GC.
    pub pinned: bool,
    /// Raw frame bytes held by this node.
    pub raw_frame_bytes: u64,
    /// Operator annotation or automatic Socratic question attached to the node.
    pub note: String,
}

/// Summary descriptor for one expiring circular-buffer segment entering the Metabolic Refinery.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExpiredSegmentSpan {
    /// Replay span identifier.
    pub span_id: u64,
    /// Raw BGRA/compressed frame bytes eligible for reclamation if unpinned.
    pub raw_frame_bytes: u64,
    /// Counterfactual `ΔTwin` surprise score `[0.0, 1.0]`.
    pub delta_twin_surprise: f32,
    /// Valence `Pain` / hazard intensity `[0.0, 1.0]` during the span.
    pub pain_signal: f32,
    /// Count of identical `(state, action -> next_state)` causal repeats observed for this transition.
    pub causal_transition_repeats: u32,
    /// Normalized background pixel clutter variance `[0.0, 1.0]` outside active HUD/target ROIs.
    pub background_clutter_variance: f32,
    /// Observed reaction latency sample (ms) during calm cruising.
    pub observed_reaction_ms: u32,
    /// Whether this span is pinned in Think-Space (`true` = retain raw frames).
    pub pinned: bool,
}

/// Distilled knowledge yield and byte-reclamation receipt from [`distill_expired_ring_segments`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefineryYield {
    /// Total raw frame bytes safely freed back to the ring pool.
    pub reclaimed_frame_bytes: u64,
    /// Count of repeated causal transitions promoted toward `/cortex/universal/` quotienting.
    pub promoted_universal_transitions: usize,
    /// Count of zero-surprise cruising spans folded into Layer-0 Digital Twin latency moments.
    pub folded_twin_cruising_samples: usize,
    /// Updated Digital Twin reaction latency EWMA (ms) after folding cruising spans.
    pub updated_reaction_ewma_ms: f32,
    /// Count of high-pain / failure spans harvested as negative DPO & `FaultInjector` masks.
    pub dpo_negative_pain_pairs: usize,
    /// Count of high-clutter background invariance samples harvested for foreground visual immunity.
    pub foreground_invariance_crops: usize,
    /// Span IDs preserved untouched because `pinned == true`.
    pub retained_pinned_spans: Vec<u64>,
}

/// Performs single-pass fractional distillation across expiring circular-buffer spans before freeing
/// unpinned raw frame bytes.
#[must_use]
pub fn distill_expired_ring_segments(
    spans: &[ExpiredSegmentSpan],
    prior_reaction_ewma_ms: f32,
) -> RefineryYield {
    let mut reclaimed_frame_bytes = 0u64;
    let mut promoted_universal_transitions = 0usize;
    let mut folded_twin_cruising_samples = 0usize;
    let mut ewma_ms = prior_reaction_ewma_ms.max(16.0);
    let mut dpo_negative_pain_pairs = 0usize;
    let mut foreground_invariance_crops = 0usize;
    let mut retained_pinned_spans = Vec::new();

    for sp in spans {
        if sp.causal_transition_repeats >= 5 {
            promoted_universal_transitions += 1;
        }
        if sp.pain_signal >= 0.60 {
            dpo_negative_pain_pairs += 1;
        } else if sp.delta_twin_surprise <= 0.15 {
            folded_twin_cruising_samples += 1;
            if sp.observed_reaction_ms > 0 {
                ewma_ms = 0.90 * ewma_ms + 0.10 * (sp.observed_reaction_ms as f32);
            }
            if sp.background_clutter_variance >= 0.50 {
                foreground_invariance_crops += 1;
            }
        }

        if sp.pinned {
            retained_pinned_spans.push(sp.span_id);
        } else {
            reclaimed_frame_bytes = reclaimed_frame_bytes.saturating_add(sp.raw_frame_bytes);
        }
    }

    RefineryYield {
        reclaimed_frame_bytes,
        promoted_universal_transitions,
        folded_twin_cruising_samples,
        updated_reaction_ewma_ms: ewma_ms,
        dpo_negative_pain_pairs,
        foreground_invariance_crops,
        retained_pinned_spans,
    }
}

/// Re-entrant efference copy ("Phantom Retina" prediction) emitted alongside an action dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReentrantSignal {
    /// Dispatched action identifier.
    pub emitted_action_id: u16,
    /// Predicted `16-byte` coarse luma signature of the post-action frame.
    pub predicted_next_luma_hash: [u8; 16],
    /// Predicted horizontal optical flow in milli-pixels (`px * 1000`).
    pub predicted_flow_dx_milli: i32,
}

/// Compares Maelstrom's self-predicted next frame ([`ReentrantSignal`]) against actual post-action
/// sensor measurements, returning normalized surprise `[0.0, 1.0]` (`> 0.50` flags hidden physics
/// anomalies such as stun, ice slip, or server rubber-banding).
///
/// /// hot_path
#[must_use]
pub fn compute_phantom_retina_surprise(
    signal: &ReentrantSignal,
    actual_luma_hash: &[u8; 16],
    actual_flow_dx_milli: i32,
) -> f32 {
    let mut bit_diff = 0u32;
    let mut i = 0usize;
    while i < 16 {
        bit_diff += (signal.predicted_next_luma_hash[i] ^ actual_luma_hash[i]).count_ones();
        i += 1;
    }
    let luma_surprise = (bit_diff as f32 / 128.0).clamp(0.0, 1.0);
    let flow_err_px = (signal
        .predicted_flow_dx_milli
        .abs_diff(actual_flow_dx_milli) as f32)
        / 1000.0;
    let flow_surprise = (flow_err_px / 20.0).clamp(0.0, 1.0);
    (0.45 * luma_surprise + 0.55 * flow_surprise).clamp(0.0, 1.0)
}

/// Judea Pearl *do*-calculus contingency counts separating self-emitted interventions (`do(Action)`)
/// from passive environmental co-occurrence (`observe(NoAction)` under identical state precondition)
/// (`PROP-UMWELT-VFS-CEREBELLUM-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalInterventionCounts {
    /// Count of episodes where Maelstrom actively emitted `do(Action)` in state $S$.
    pub do_action_trials: u32,
    /// Count of `do(Action)` episodes where target outcome $O$ occurred.
    pub do_action_outcomes: u32,
    /// Count of passive `observe(NoAction)` episodes in state $S$.
    pub passive_observe_trials: u32,
    /// Count of passive `observe(NoAction)` episodes where outcome $O$ still occurred naturally.
    pub passive_observe_outcomes: u32,
}

impl CausalInterventionCounts {
    /// hot_path
    ///
    /// Computes signed causal lift $P(O \mid \text{do}(A)) - P(O \mid \text{observe}(\neg A))$ in
    /// permille (`-1000..=+1000`), returning `None` until both arms have `>= min_arm_samples`.
    ///
    /// Prevents superstitious correlations (e.g., *"Screen flashes red -> press Heal -> sometimes die
    /// => Heal causes Death!"*) from entering `LadderRung` promotion.
    #[must_use]
    pub const fn causal_lift_permille(&self, min_arm_samples: u32) -> Option<i16> {
        let floor = if min_arm_samples == 0 {
            1
        } else {
            min_arm_samples
        };
        if self.do_action_trials < floor || self.passive_observe_trials < floor {
            return None;
        }
        let p_do = ((self.do_action_outcomes as i64) * 1_000) / (self.do_action_trials as i64);
        let p_obs =
            ((self.passive_observe_outcomes as i64) * 1_000) / (self.passive_observe_trials as i64);
        let diff = p_do - p_obs;
        let clamped = if diff < -1_000 {
            -1_000
        } else if diff > 1_000 {
            1_000
        } else {
            diff
        };
        Some(clamped as i16)
    }
}

/// Fixed 32-slot perceptual hash bank storing rejected/hallucinated VLM proposals as
/// **Immunological Antibodies** (`PROP-UMWELT-VFS-CEREBELLUM-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImmunologicalAntibodyBank {
    hashes: [u64; 32],
    len: usize,
    cursor: usize,
}

impl Default for ImmunologicalAntibodyBank {
    fn default() -> Self {
        Self {
            hashes: [0; 32],
            len: 0,
            cursor: 0,
        }
    }
}

impl ImmunologicalAntibodyBank {
    /// Records a rejected/hallucinated perceptual proposal signature into the fixed 32-slot ring.
    pub fn register_rejected_signature(&mut self, perceptual_hash: u64) {
        self.hashes[self.cursor] = perceptual_hash;
        self.cursor = (self.cursor + 1) & 31;
        if self.len < 32 {
            self.len += 1;
        }
    }

    /// hot_path
    ///
    /// Returns `true` in nanoseconds (`POPCNT` Hamming distance `<= max_hamming_bits`) when a
    /// candidate perceptual signature matches a previously rejected illusion.
    #[must_use]
    pub const fn is_suppressed(&self, candidate_hash: u64, max_hamming_bits: u32) -> bool {
        let mut i = 0usize;
        while i < self.len {
            if (self.hashes[i] ^ candidate_hash).count_ones() <= max_hamming_bits {
                return true;
            }
            i += 1;
        }
        false
    }
}

/// Per-span "Zero-Entropy Telemetry Economy" residual signals normally discarded by naive bots
/// (`PROP-UMWELT-VFS-CEREBELLUM-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZeroEntropyTelemetrySample {
    /// Peak frame-to-frame delta jitter in microseconds (`> 12_000 us` predicts entity/shader surge).
    pub frame_dt_jitter_us: u32,
    /// Human operator cursor hover reversals + backspace count during Co-Pilot UI interaction.
    pub human_hesitation_reversals: u16,
    /// Minimum observed vitality permille during the encounter (`1..=50` while surviving = near-miss!).
    pub min_survived_hp_permille: u16,
    /// `true` if the avatar survived the span without death/reset.
    pub survived_span: bool,
}

/// Extracted diagnostic & learning multipliers from [`harvest_zero_entropy_telemetry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZeroEntropyHarvestVerdict {
    /// `true` when frame-time jitter signals impending dense entity spawn or physics load spike.
    pub scene_complexity_surge: bool,
    /// Normalized `0..=1000` UI cognitive-friction index for Digital Twin hesitation + UX heatmaps.
    pub ui_cognitive_friction_permille: u16,
    /// Boundary-gradient learning weight (`10` on survived near-miss `<= 5%` HP, `1` otherwise).
    pub markov_boundary_weight_multiplier: u8,
}

/// hot_path
///
/// Converts frame jitter, human UI hesitation, and survived near-misses into actionable sensors and
/// `10x` Markov boundary-gradient multipliers.
#[must_use]
pub const fn harvest_zero_entropy_telemetry(
    sample: ZeroEntropyTelemetrySample,
) -> ZeroEntropyHarvestVerdict {
    let scene_complexity_surge = sample.frame_dt_jitter_us >= 12_000;
    let friction_raw = (sample.human_hesitation_reversals as u32) * 125;
    let ui_cognitive_friction_permille = if friction_raw > 1_000 {
        1_000
    } else {
        friction_raw as u16
    };
    let is_near_miss = sample.survived_span
        && sample.min_survived_hp_permille > 0
        && sample.min_survived_hp_permille <= 50;
    ZeroEntropyHarvestVerdict {
        scene_complexity_surge,
        ui_cognitive_friction_permille,
        markov_boundary_weight_multiplier: if is_near_miss { 10 } else { 1 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refinery_harvests_four_fractions_preserves_pinned_spans_and_scores_phantom_retina() {
        let spans = [
            // 1. Calm cruising with background clutter + repeated causal rule (unpinned -> freed).
            ExpiredSegmentSpan {
                span_id: 101,
                raw_frame_bytes: 4_000_000,
                delta_twin_surprise: 0.05,
                pain_signal: 0.0,
                causal_transition_repeats: 7,
                background_clutter_variance: 0.72,
                observed_reaction_ms: 200,
                pinned: false,
            },
            // 2. High-pain damage event pinned in Think-Space -> DPO pair harvested, 0 bytes freed!
            ExpiredSegmentSpan {
                span_id: 102,
                raw_frame_bytes: 8_000_000,
                delta_twin_surprise: 0.80,
                pain_signal: 0.85,
                causal_transition_repeats: 1,
                background_clutter_variance: 0.20,
                observed_reaction_ms: 0,
                pinned: true,
            },
        ];

        let y = distill_expired_ring_segments(&spans, 220.0);
        assert_eq!(y.reclaimed_frame_bytes, 4_000_000);
        assert_eq!(y.retained_pinned_spans, alloc::vec![102]);
        assert_eq!(y.promoted_universal_transitions, 1);
        assert_eq!(y.folded_twin_cruising_samples, 1);
        assert_eq!(y.foreground_invariance_crops, 1);
        assert_eq!(y.dpo_negative_pain_pairs, 1);
        assert!((y.updated_reaction_ewma_ms - 218.0).abs() < 0.01);

        // Phantom Retina: predicted +12 px yaw flow, actual 0 px (stunned / wall-blocked) -> high surprise!
        let sig = ReentrantSignal {
            emitted_action_id: 3,
            predicted_next_luma_hash: [0xAA; 16],
            predicted_flow_dx_milli: 12_000,
        };
        let aligned = compute_phantom_retina_surprise(&sig, &[0xAA; 16], 11_800);
        let stunned = compute_phantom_retina_surprise(&sig, &[0x55; 16], 0);
        assert!(aligned < 0.05);
        assert!(stunned > 0.70);

        // Pearl do-calculus rejects superstitious correlation ("pressed Heal during lethal bleed -> died"):
        // P(Death | do(Heal)) = 2/10 (20%), P(Death | observe(NoHeal)) = 8/10 (80%) -> causal lift = -600 permille!
        let heal_vs_death = CausalInterventionCounts {
            do_action_trials: 10,
            do_action_outcomes: 2,
            passive_observe_trials: 10,
            passive_observe_outcomes: 8,
        };
        assert_eq!(heal_vs_death.causal_lift_permille(5), Some(-600));

        // Immunological antibody suppresses near-duplicate hallucinated VLM crop signature (`<= 4` bits).
        let mut bank = ImmunologicalAntibodyBank::default();
        bank.register_rejected_signature(0xDEAD_BEEF_CAFE_0000);
        assert!(bank.is_suppressed(0xDEAD_BEEF_CAFE_0003, 4));
        assert!(!bank.is_suppressed(0x0000_1111_2222_3333, 4));

        // Zero-entropy harvester awards 10x Markov boundary gradient on survived 3% HP near-miss.
        let verdict = harvest_zero_entropy_telemetry(ZeroEntropyTelemetrySample {
            frame_dt_jitter_us: 15_500,
            human_hesitation_reversals: 4,
            min_survived_hp_permille: 30,
            survived_span: true,
        });
        assert!(verdict.scene_complexity_surge);
        assert_eq!(verdict.ui_cognitive_friction_permille, 500);
        assert_eq!(verdict.markov_boundary_weight_multiplier, 10);
    }
}
