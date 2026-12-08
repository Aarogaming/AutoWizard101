//! `metabolic_refinery`: Zero-Waste Circular Telemetry Distillation, Think-Space Pinned-Node GC
//! Immunity, and Re-Entrant "Phantom Retina" Self-Awareness (`PROP-METABOLIC-REFINERY-01`).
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
    }
}
