//! `digital_twin`: 3-Layer Player Identity Stack (Somatic Twin + Character Role Mask + Cyborg
//! Assist Dial), Foveated Peripheral Notice Delay, and Shadow-Twin Counterfactual Divergence
//! (`PROP-DIGITAL-TWIN-01`).
//!
//! # Architectural Contract
//! 1. **Layer 0 (`SomaticTwinParams`)** models the operator's unconscious physical cadence:
//!    Fitts's Law throughput, overshoot ratio, reaction latency moments, key dwell/overlap, and
//!    idle camera-check rhythm.
//! 2. **Layer 1 (`CharacterRoleMask`)** modulates tactical choice via an [`IntentAllocation`]
//!    prior and preferred engagement envelope without corrupting Layer 0 somatic weights.
//! 3. **Layer 2 (`cyborg_assist_blend` in `[0.0, 1.0]`)** interpolates smoothly between `1:1`
//!    human emulation (`0.0`, including foveal saccade notice delay) and superhuman reaction/aim
//!    precision (`1.0`) while keeping the player's tactical decision signature intact.
//! 4. **Shadow-Twin Divergence (`evaluate_shadow_twin_divergence`)** scores `ΔTwin` surprise
//!    during human play and flags `4 s` (`[-2 s, +2 s]`) Socratic micro-pins when the human
//!    deviates sharply from the Twin's prediction.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use crate::data_service::{CallSpec, ModuleRegistry};
use crate::gamer_cognition::IntentAllocation;
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_core::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.player.digital_twin",
        inputs: &[
            "somatic-params",
            "role-mask",
            "cyborg-blend",
            "observed-human-action",
        ],
        outputs: &["twin-timing-envelope", "shadow-twin-divergence"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.cognition.gamer"],
};

/// Layer 0: Operator-specific physical and perceptual motor fingerprint.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SomaticTwinParams {
    /// Fitts's Law index of performance (bits per second, typically `8.0..=14.0`).
    pub fitts_throughput_bits_per_s: f32,
    /// Fractional cursor overshoot before micro-correction (`0.0..=0.25`).
    pub overshoot_ratio: f32,
    /// Baseline foveal visual reaction latency mean (ms, typically `180..=260`).
    pub reaction_mu_ms: f32,
    /// Reaction latency standard deviation (ms).
    pub reaction_sigma_ms: f32,
    /// Mean key-hold dwell duration for discrete taps (ms).
    pub key_dwell_mean_ms: u32,
    /// Transition cadence between opposing movement keys in ms (`< 0` gap, `> 0` overlap).
    pub key_overlap_cadence_ms: i32,
    /// Spontaneous camera-pan / flank-check rate during quiet cruising (Hz).
    pub idle_camera_check_hz: f32,
}

impl Default for SomaticTwinParams {
    fn default() -> Self {
        Self {
            fitts_throughput_bits_per_s: 10.5,
            overshoot_ratio: 0.06,
            reaction_mu_ms: 215.0,
            reaction_sigma_ms: 28.0,
            key_dwell_mean_ms: 78,
            key_overlap_cadence_ms: -14,
            idle_camera_check_hz: 0.35,
        }
    }
}

/// Layer 1: In-world character / build persona envelope layered over [`SomaticTwinParams`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterRoleMask {
    /// Persona identifier (e.g., `"fire_glass_cannon"`, `"ice_frontline_tank"`).
    pub role_id: alloc::string::String,
    /// Tactical intent prior biasing [`crate::markov_troubleshooter::MarkovTroubleshooter`] ties.
    pub intent_bias: IntentAllocation,
    /// Preferred normalized target distance `[0.0, 1.0]` (`0.15` melee, `0.75` ranged caster).
    pub preferred_engagement_range_norm: f32,
    /// Minimum normalized mana/pip/ammo reserve `[0.0, 1.0]` maintained before aggressive bursts.
    pub resource_reserve_floor: f32,
}

impl Default for CharacterRoleMask {
    fn default() -> Self {
        Self {
            role_id: alloc::string::String::from("balanced_adventurer"),
            intent_bias: IntentAllocation::default(),
            preferred_engagement_range_norm: 0.45,
            resource_reserve_floor: 0.25,
        }
    }
}

/// Composed 3-Layer Digital Twin profile (`Layer 0 + Layer 1 + Layer 2 Cyborg Blend`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DigitalTwinProfile {
    /// Layer 0 physical cadence baseline.
    pub somatic: SomaticTwinParams,
    /// Layer 1 character role mask.
    pub role_mask: CharacterRoleMask,
    /// Layer 2 `Twin <-> Cyborg` dial in `[0.0, 1.0]` (`0.0` = pure human Twin, `1.0` = optimal speed).
    pub cyborg_assist_blend: f32,
}

impl Default for DigitalTwinProfile {
    fn default() -> Self {
        Self {
            somatic: SomaticTwinParams::default(),
            role_mask: CharacterRoleMask::default(),
            cyborg_assist_blend: 0.0,
        }
    }
}

impl DigitalTwinProfile {
    /// Computes effective perceptual notice + reaction delay (ms), modeling **Foveated Attention**:
    /// visual events far in the screen periphery (`peripheral_eccentricity_norm -> 1.0`) incur up
    /// to `+240 ms` saccade discovery latency unless an `audio_transient_spike` triggers an
    /// immediate cross-modal reflex, scaled down smoothly as `cyborg_assist_blend -> 1.0`.
    ///
    /// /// hot_path
    #[must_use]
    pub fn effective_reaction_delay_ms(
        &self,
        peripheral_eccentricity_norm: f32,
        audio_transient_spike: bool,
    ) -> u32 {
        let blend = self.cyborg_assist_blend.clamp(0.0, 1.0);
        let ecc = peripheral_eccentricity_norm.clamp(0.0, 1.0);
        let peripheral_penalty_ms = if audio_transient_spike {
            15.0 * ecc
        } else {
            240.0 * ecc * ecc
        };
        let human_ms = (self.somatic.reaction_mu_ms + peripheral_penalty_ms).max(40.0);
        // At `cyborg_assist_blend == 1.0`, reaction floor compresses to a single 16 ms frame tick.
        let blended = human_ms * (1.0 - blend) + 16.0 * blend;
        blended as u32
    }

    /// Computes Fitts's Law cursor acquisition duration (ms) for `index_of_difficulty_bits`,
    /// blending human motor throughput + overshoot settle time against `cyborg_assist_blend`.
    ///
    /// /// hot_path
    #[must_use]
    pub fn effective_aim_duration_ms(&self, index_of_difficulty_bits: f32) -> u32 {
        let blend = self.cyborg_assist_blend.clamp(0.0, 1.0);
        let tp = self.somatic.fitts_throughput_bits_per_s.max(2.0);
        let base_ms = (index_of_difficulty_bits.max(0.5) / tp) * 1000.0;
        let overshoot_settle_ms = base_ms * self.somatic.overshoot_ratio.clamp(0.0, 0.5) * 1.4;
        let human_aim_ms = 55.0 + base_ms + overshoot_settle_ms;
        let blended = human_aim_ms * (1.0 - blend) + 20.0 * blend;
        blended as u32
    }
}

/// Result of comparing a live human action against the Shadow-Twin's counterfactual prediction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShadowTwinDivergence {
    /// Normalized surprise score `[0.0, 1.0]` combining action mismatch and timing z-score.
    pub delta_twin_score: f32,
    /// Whether Studio / Metabolic Refinery should pin a `[-2 s, +2 s]` Socratic micro-clip.
    pub pin_socratic_micro_span: bool,
    /// Pre-event ring-buffer retention window (ms) when pinned.
    pub span_pre_ms: u32,
    /// Post-event ring-buffer retention window (ms) when pinned.
    pub span_post_ms: u32,
}

/// Evaluates counterfactual divergence (`ΔTwin`) between the Shadow-Twin's predicted action/timing
/// and what the human operator actually executed during passive shadow observation.
///
/// /// hot_path
#[must_use]
pub fn evaluate_shadow_twin_divergence(
    twin: &DigitalTwinProfile,
    predicted_action_id: u16,
    observed_human_action_id: u16,
    predicted_delay_ms: u32,
    observed_human_delay_ms: u32,
) -> ShadowTwinDivergence {
    let action_mismatch = if predicted_action_id == observed_human_action_id {
        0.0
    } else {
        0.65
    };
    let timing_diff = predicted_delay_ms.abs_diff(observed_human_delay_ms) as f32;
    let sigma = twin.somatic.reaction_sigma_ms.max(15.0);
    let timing_surprise = ((timing_diff / (3.0 * sigma)).clamp(0.0, 1.0)) * 0.35;
    let delta_twin_score = (action_mismatch + timing_surprise).clamp(0.0, 1.0);
    let pin = delta_twin_score >= 0.55;
    ShadowTwinDivergence {
        delta_twin_score,
        pin_socratic_micro_span: pin,
        span_pre_ms: if pin { 2_000 } else { 0 },
        span_post_ms: if pin { 2_000 } else { 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digital_twin_blends_foveal_delay_fitts_aim_and_flags_socratic_shadow_divergence() {
        let mut twin = DigitalTwinProfile::default();
        // Peripheral visual event without audio cue incurs large saccade delay (~455 ms).
        let periph_quiet = twin.effective_reaction_delay_ms(1.0, false);
        // Audio transient spike shortcuts peripheral blindness (~230 ms).
        let periph_audio = twin.effective_reaction_delay_ms(1.0, true);
        assert!(periph_quiet > periph_audio + 150);

        // Cyborg assist blend = 1.0 compresses delay to 16 ms single-tick floor.
        twin.cyborg_assist_blend = 1.0;
        assert_eq!(twin.effective_reaction_delay_ms(1.0, false), 16);
        assert_eq!(twin.effective_aim_duration_ms(4.0), 20);

        // Shadow-Twin divergence: matching action + close timing -> no micro-pin.
        twin.cyborg_assist_blend = 0.0;
        let calm = evaluate_shadow_twin_divergence(&twin, 7, 7, 210, 225);
        assert!(!calm.pin_socratic_micro_span);
        assert!(calm.delta_twin_score < 0.25);

        // Divergent human choice (e.g. human shielded instead of attacking) -> pins 4s Socratic clip!
        let surprise = evaluate_shadow_twin_divergence(&twin, 7, 12, 210, 310);
        assert!(surprise.pin_socratic_micro_span);
        assert_eq!(surprise.span_pre_ms, 2_000);
        assert_eq!(surprise.span_post_ms, 2_000);
    }
}
