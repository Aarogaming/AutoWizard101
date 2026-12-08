#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `gamer_cognition`: "Default Gamer" cognitive funnel, first-person `EgocentricFrame` Umwelt,
//! and 60 Hz Homeostatic `ValenceState` Governor (`PROP-GAMER-MARKOV-BRAIN-01`,
//! `PROP-EGOCENTRIC-UMWELT-01`, `PROP-VALENCE-GOVERNOR-01`).
//!
//! Compresses multi-entity world/UI observations into a fixed 7-slot working-memory scratchpad
//! (`GamerFocusScratchpad`), normalizes cross-genre survival pressure via `TimeToFailure` vs.
//! `TimeToRecover` (`TTF / TTR`), tracks 3-beat animation telegraphs (`Startup -> Active ->
//! Recovery`), computes efference-copy `agency_discrepancy`, and outputs `GovernorFrame` thresholds.

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.cognition.gamer-governor",
        inputs: &[
            "egocentric-percepts",
            "intent-allocation",
            "valence-state",
            "ttf-telemetry",
        ],
        outputs: &[
            "gamer-focus-scratchpad",
            "governor-frame",
            "survival-triage-tier",
            "buffered-actuation-phase",
        ],
        subscribes: &[DataTopic::Context, DataTopic::Resources],
        publishes: &[DataTopic::Governance],
    }],
    calls: &[],
};

/// Active conscious operating plane (`PROP-EGOCENTRIC-UMWELT-01`, `SQVS` §1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RealityMode {
    /// Cursor-locked or direct-avatar 3D/2D world play (polar body-relative coordinates).
    EmbodiedAvatar,
    /// In-game menus, inventories, dialogue modals, or title screens.
    #[default]
    DiegeticInterface,
    /// Non-embodied 2D OS desktop, IDE, browser, or multi-window productivity workflow.
    DesktopMetaSpace,
}

impl RealityMode {
    /// Compact 2-bit encoding (`0..=2`) packed into [`crate::markov_troubleshooter::CanonicalStateKey`].
    #[must_use]
    pub const fn to_bits(self) -> u8 {
        match self {
            Self::EmbodiedAvatar => 1,
            Self::DiegeticInterface => 0,
            Self::DesktopMetaSpace => 2,
        }
    }
}

/// Body-relative polar percept inside [`EgocentricFrame`] (`PROP-EGOCENTRIC-UMWELT-01`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RelativePercept {
    /// Compact deterministic entity/anchor hash or slot index.
    pub percept_id: u32,
    /// Normalized range from avatar/crosshair `[0.0, 1.0]` (`0.0` = contact).
    pub distance_norm: f32,
    /// Bearing relative to current gaze heading in radians `[-PI, PI]` (`0.0` = dead ahead).
    pub angle_rad_from_gaze: f32,
    /// Vertical elevation relative to horizon `[-1.0, 1.0]`.
    pub elevation_norm: f32,
    /// Salience/urgency score `[0.0, 1.0]`.
    pub salience: f32,
    /// `true` if hostile/damaging hazard; `false` if goal/affordance.
    pub is_hazard: bool,
}

/// Projects a screen-space `(px, py)` target on a `(width, height)` viewport with horizontal FOV
/// `hfov_rad` into a body-relative [`RelativePercept`].
#[must_use]
pub fn project_screen_to_egocentric_percept(
    percept_id: u32,
    px: f32,
    py: f32,
    width: f32,
    height: f32,
    estimated_distance_norm: f32,
    hfov_rad: f32,
    salience: f32,
    is_hazard: bool,
) -> RelativePercept {
    let w = if width > 1.0 { width } else { 1.0 };
    let h = if height > 1.0 { height } else { 1.0 };
    let nx = ((px / w) - 0.5) * 2.0;
    let ny = (0.5 - (py / h)) * 2.0;
    let fov = if hfov_rad.is_finite() && hfov_rad > 0.1 {
        hfov_rad
    } else {
        core::f32::consts::FRAC_PI_2
    };
    RelativePercept {
        percept_id,
        distance_norm: estimated_distance_norm.clamp(0.0, 1.0),
        angle_rad_from_gaze: (nx * 0.5 * fov).clamp(-core::f32::consts::PI, core::f32::consts::PI),
        elevation_norm: ny.clamp(-1.0, 1.0),
        salience: salience.clamp(0.0, 1.0),
        is_hazard,
    }
}

/// hot_path
///
/// Computes efference-copy `agency_discrepancy` in `[0.0, 1.0]` comparing commanded motor speed
/// `[0.0, 1.0]` against observed visual/coordinate velocity `[0.0, 1.0]` (`SQVS Gate D5`).
#[must_use]
pub fn compute_agency_discrepancy(
    commanded_speed_norm: f32,
    observed_motion_norm: f32,
    window_focused: bool,
) -> f32 {
    if !window_focused && commanded_speed_norm > 0.05 {
        return 1.0;
    }
    let cmd = commanded_speed_norm.clamp(0.0, 1.0);
    let obs = observed_motion_norm.clamp(0.0, 1.0);
    if cmd <= 0.05 {
        return 0.0;
    }
    ((cmd - obs).max(0.0) / cmd).clamp(0.0, 1.0)
}

/// First-person egocentric perception frame (`PROP-EGOCENTRIC-UMWELT-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EgocentricFrame {
    /// Active operating plane (`EmbodiedAvatar`, `DiegeticInterface`, `DesktopMetaSpace`).
    pub reality_mode: RealityMode,
    /// Normalized primary vitality (`HP`, solvency, or stack headroom) in `[0.0, 1.0]`.
    pub vitality_norm: f32,
    /// Normalized primary action resource (`Mana`, pips, stamina) in `[0.0, 1.0]`.
    pub resource_norm: f32,
    /// Efference-copy discrepancy `[0.0, 1.0]` (`> 0.6` signals snag, stun, or lost focus).
    pub agency_discrepancy: f32,
    /// Body-relative polar percepts sorted by salience.
    pub percepts: Vec<RelativePercept>,
}

/// Operator/persona tactical stance weights `[0.0, 1.0]` (`PROP-VALENCE-GOVERNOR-01`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IntentAllocation {
    /// Weight placed on survival and damage avoidance.
    pub survival: f32,
    /// Weight placed on traversal and execution speed.
    pub speed: f32,
    /// Weight placed on loot/economy/DPS greed.
    pub yield_greed: f32,
    /// Weight placed on aggro/detection avoidance.
    pub stealth: f32,
    /// Weight placed on epistemic exploration of unvisited affordances.
    pub curiosity: f32,
}

impl Default for IntentAllocation {
    fn default() -> Self {
        Self {
            survival: 0.70,
            speed: 0.50,
            yield_greed: 0.50,
            stealth: 0.30,
            curiosity: 0.40,
        }
    }
}

/// Homeostatic internal affect signals `[0.0, 1.0]` (`PROP-VALENCE-GOVERNOR-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ValenceState {
    /// Acute survival/snag/attrition stress (`-dHP`, low `TTF`, high `agency_discrepancy`).
    pub pain_level: f32,
    /// Recent monotonic objective/yield progress momentum.
    pub award_momentum: f32,
    /// Novelty / low Markov visit count uncertainty.
    pub epistemic_uncertainty: f32,
}

/// 60 Hz output of the Homeostatic Governor modulating CVT reflex/deliberative ratio and caution.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GovernorFrame {
    /// `1.0` = pure compiled System-1 reflex overdrive; `0.0` = deep System-2/Markov lookahead.
    pub reflex_vs_deliberative_ratio: f32,
    /// Multiplier (`>= 1.0` under pain) tightening safety/veto thresholds without recompiling cards.
    pub caution_threshold_scale: f32,
    /// Additive routing bias favoring defensive/recovery cards (`[-1.0, 1.0]`).
    pub survival_routing_bias: f32,
}

/// hot_path
///
/// Computes the 60 Hz [`GovernorFrame`] from [`IntentAllocation`], [`ValenceState`], and
/// `agency_discrepancy` (`SQVS Gate D4`).
#[must_use]
pub fn evaluate_homeostatic_governor(
    intent: IntentAllocation,
    valence: ValenceState,
    agency_discrepancy: f32,
) -> GovernorFrame {
    let pain = valence
        .pain_level
        .clamp(0.0, 1.0)
        .max(agency_discrepancy.clamp(0.0, 1.0) * 0.85);
    let unc = valence.epistemic_uncertainty.clamp(0.0, 1.0);
    let award = valence.award_momentum.clamp(0.0, 1.0);
    let surv_w = intent.survival.clamp(0.0, 1.0);
    let speed_w = intent.speed.clamp(0.0, 1.0);

    // High speed + award pushes toward reflex overdrive; pain or epistemic uncertainty downshifts to lookahead.
    let raw_cvt = 0.55 + 0.35 * speed_w + 0.15 * award - 0.50 * pain - 0.45 * unc;
    let caution_scale = 1.0 + pain * (0.75 + 0.75 * surv_w) + unc * 0.35;
    let surv_bias = (pain * (0.6 + 0.4 * surv_w)
        - intent.yield_greed.clamp(0.0, 1.0) * 0.25 * (1.0 - pain))
        .clamp(-1.0, 1.0);

    GovernorFrame {
        reflex_vs_deliberative_ratio: raw_cvt.clamp(0.05, 1.0),
        caution_threshold_scale: caution_scale.clamp(0.8, 3.0),
        survival_routing_bias: surv_bias,
    }
}

/// Four-tier gamer survival triage (`TTF` vs `TTR`, `PROP-GAMER-MARKOV-BRAIN-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SurvivalPriorityTier {
    /// Tier 0: Immediate run-ending threat (`TTF <= 1.25 * TTR` or critical board/HP floor).
    LethalInterlock = 0,
    /// Tier 1: Resource/HP bleeding faster than sustain (`TTF <= 2.75 * TTR`).
    AttritionStarvation = 1,
    /// Tier 2: Cornered geometry or rising board entropy (`entropy >= 0.68`).
    PositionalTempoTrap = 2,
    /// Tier 3: Safe window for maximal objective/DPS extraction.
    SafeGreedWindow = 3,
}

/// hot_path
///
/// Normalizes survival urgency across genres (`RPG HP/DPS`, *Tetris* stack top-out, *Monopoly* rent
/// solvency) into [`SurvivalPriorityTier`] and normalized `pain_level` `[0.0, 1.0]`.
#[must_use]
pub fn evaluate_time_to_failure_triage(
    ttf_ms: u32,
    ttr_ms: u32,
    positional_entropy_norm: f32,
) -> (SurvivalPriorityTier, f32) {
    let eff_ttr = ttr_ms.max(100);
    let entropy = positional_entropy_norm.clamp(0.0, 1.0);
    if ttf_ms <= eff_ttr.saturating_mul(5) / 4 {
        (SurvivalPriorityTier::LethalInterlock, 1.0)
    } else if ttf_ms <= eff_ttr.saturating_mul(11) / 4 {
        let ratio = (eff_ttr as f32 * 2.75 - ttf_ms as f32) / (eff_ttr as f32 * 1.5);
        (
            SurvivalPriorityTier::AttritionStarvation,
            (0.60 + 0.35 * ratio.clamp(0.0, 1.0)).clamp(0.60, 0.95),
        )
    } else if entropy >= 0.68 {
        (
            SurvivalPriorityTier::PositionalTempoTrap,
            (0.35 + 0.30 * entropy).clamp(0.35, 0.65),
        )
    } else {
        (SurvivalPriorityTier::SafeGreedWindow, entropy * 0.25)
    }
}

/// Dedicated semantic slots in the 7-chunk working-memory scratchpad (`Miller's 7±2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusSlotRole {
    /// Slot 0: Highest-priority instant-fail hazard or telegraph.
    LethalInterlock = 0,
    /// Slot 1: Primary contested enemy/obstacle.
    ActiveThreat = 1,
    /// Slot 2: Immediate tactical sub-goal target.
    CurrentSubGoal = 2,
    /// Slot 3: Tightest bottleneck resource (HP, Mana, Pips, Stack Headroom).
    LimitingResource = 3,
    /// Slot 4: Nearest safe cover/door/escape vector.
    BailoutAnchor = 4,
    /// Slot 5: Highest-value ready interactable or card affordance.
    ActiveAffordance = 5,
    /// Slot 6: Volatile held item, clipboard register, or stacked buff latch.
    HeldRegister = 6,
}

/// One compressed working-memory chunk occupying [`GamerFocusScratchpad`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SalientChunk {
    /// Assigned functional role (`0..7`).
    pub role: FocusSlotRole,
    /// Deterministic subject identifier or hash.
    pub subject_id: u32,
    /// Salience `[0.0, 1.0]`.
    pub salience: f32,
    /// Body-relative bearing octant `0..8` (`0` = front).
    pub octant: u8,
    /// Monotonic tick when last refreshed (drives working-memory decay).
    pub refreshed_tick: u64,
}

/// Zero-heap 7-slot working-memory attention bottleneck (`PROP-GAMER-MARKOV-BRAIN-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GamerFocusScratchpad {
    /// Fixed 7-chunk working-memory array indexed by [`FocusSlotRole`].
    pub slots: [Option<SalientChunk>; 7],
}

impl GamerFocusScratchpad {
    /// Inserts or replaces the chunk for `chunk.role` if vacant, expired (`max_age_ticks`), or
    /// strictly out-saliented.
    pub fn promote_chunk(&mut self, chunk: SalientChunk, current_tick: u64, max_age_ticks: u64) {
        let idx = chunk.role as usize;
        let replace = match self.slots[idx] {
            None => true,
            Some(prev) => {
                current_tick.saturating_sub(prev.refreshed_tick) > max_age_ticks
                    || chunk.salience >= prev.salience
            }
        };
        if replace {
            self.slots[idx] = Some(chunk);
        }
    }

    /// Evicts stale working-memory chunks older than `max_age_ticks`.
    pub fn evict_expired(&mut self, current_tick: u64, max_age_ticks: u64) {
        for slot in &mut self.slots {
            if let Some(c) = slot {
                if current_tick.saturating_sub(c.refreshed_tick) > max_age_ticks {
                    *slot = None;
                }
            }
        }
    }

    /// Packs occupied working-memory slot presence into a 7-bit latch mask (`0..=127`) for
    /// [`crate::markov_troubleshooter::CanonicalStateKey`].
    #[must_use]
    pub fn active_latch_mask(&self) -> u8 {
        let mut mask = 0u8;
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.is_some() {
                mask |= 1u8 << i;
            }
        }
        mask
    }
}

/// Learned 3-beat animation telegraph timing (`Startup -> Active -> Recovery`) for an entity class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegraphCadence {
    /// Archetype or boss attack hash.
    pub signature_id: u32,
    /// EMA of startup wind-up duration before active hitbox (`ms`).
    pub startup_ms: u32,
    /// EMA of active hitbox/hazard duration (`ms`).
    pub active_ms: u32,
    /// EMA of post-attack punish/recovery window (`ms`).
    pub recovery_ms: u32,
    /// Observation count.
    pub observations: u32,
}

/// Fixed 16-slot session cache learning enemy telegraph timings and habits mid-match.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityHabitCache {
    entries: [Option<TelegraphCadence>; 16],
}

impl EntityHabitCache {
    /// Records an observed `(startup_ms, active_ms, recovery_ms)` telegraph cycle in $O(1)$.
    pub fn observe_telegraph(
        &mut self,
        signature_id: u32,
        startup_ms: u32,
        active_ms: u32,
        recovery_ms: u32,
    ) -> TelegraphCadence {
        for slot in &mut self.entries {
            if let Some(existing) = slot {
                if existing.signature_id == signature_id {
                    existing.startup_ms = (existing.startup_ms * 3 + startup_ms) / 4;
                    existing.active_ms = (existing.active_ms * 3 + active_ms) / 4;
                    existing.recovery_ms = (existing.recovery_ms * 3 + recovery_ms) / 4;
                    existing.observations = existing.observations.saturating_add(1);
                    return *existing;
                }
            }
        }
        let fresh = TelegraphCadence {
            signature_id,
            startup_ms,
            active_ms,
            recovery_ms,
            observations: 1,
        };
        // Insert into first empty slot, or evict least-observed slot.
        let mut min_idx = 0usize;
        let mut min_obs = u32::MAX;
        for (i, slot) in self.entries.iter().enumerate() {
            match slot {
                None => {
                    self.entries[i] = Some(fresh);
                    return fresh;
                }
                Some(e) if e.observations < min_obs => {
                    min_obs = e.observations;
                    min_idx = i;
                }
                _ => {}
            }
        }
        self.entries[min_idx] = Some(fresh);
        fresh
    }

    /// Looks up learned telegraph timing for `signature_id`.
    #[must_use]
    pub fn lookup(&self, signature_id: u32) -> Option<TelegraphCadence> {
        self.entries
            .iter()
            .flatten()
            .find(|e| e.signature_id == signature_id)
            .copied()
    }
}

/// Schedules a decided action into the target engine's input-buffer window (`50–100 ms` before
/// current recovery ends), modulated by `cyborg_optimization_blend` (`0.0` = human reaction jitter,
/// `1.0` = frame-exact buffer entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputBufferPhaser {
    /// Engine pre-recovery input buffer window (`ms`, typical `65 ms`).
    pub engine_buffer_window_ms: u64,
    /// Baseline human visual-motor reaction floor (`ms`, typical `165 ms`).
    pub twin_reaction_floor_ms: u64,
}

impl Default for InputBufferPhaser {
    fn default() -> Self {
        Self {
            engine_buffer_window_ms: 65,
            twin_reaction_floor_ms: 165,
        }
    }
}

impl InputBufferPhaser {
    /// Computes the target monotonic dispatch timestamp (`ms`) for an action decided at
    /// `decided_at_ms` while current animation recovery ends at `recovery_ends_at_ms`.
    #[must_use]
    pub fn schedule_dispatch_ms(
        self,
        decided_at_ms: u64,
        recovery_ends_at_ms: u64,
        cyborg_blend: f32,
    ) -> u64 {
        let blend = cyborg_blend.clamp(0.0, 1.0);
        let buffer_entry_ms = recovery_ends_at_ms.saturating_sub(self.engine_buffer_window_ms);
        let human_delay = ((1.0 - blend) * self.twin_reaction_floor_ms as f32) as u64;
        let earliest_human_ms = decided_at_ms.saturating_add(human_delay);
        buffer_entry_ms.max(earliest_human_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamer_scratchpad_ttf_triage_governor_and_habit_cache_behave_deterministically() {
        let (tier0, pain0) = evaluate_time_to_failure_triage(400, 500, 0.2);
        assert_eq!(tier0, SurvivalPriorityTier::LethalInterlock);
        assert!((pain0 - 1.0).abs() < 1e-5);

        let (tier3, pain3) = evaluate_time_to_failure_triage(5_000, 400, 0.2);
        assert_eq!(tier3, SurvivalPriorityTier::SafeGreedWindow);
        assert!(pain3 < 0.1);

        let snag = compute_agency_discrepancy(0.9, 0.05, true);
        assert!(snag > 0.9);
        let gov = evaluate_homeostatic_governor(
            IntentAllocation::default(),
            ValenceState {
                pain_level: pain0,
                award_momentum: 0.1,
                epistemic_uncertainty: 0.5,
            },
            snag,
        );
        assert!(gov.caution_threshold_scale > 2.0);
        assert!(gov.reflex_vs_deliberative_ratio < 0.25);

        let mut pad = GamerFocusScratchpad::default();
        pad.promote_chunk(
            SalientChunk {
                role: FocusSlotRole::LethalInterlock,
                subject_id: 42,
                salience: 0.95,
                octant: 0,
                refreshed_tick: 10,
            },
            10,
            30,
        );
        assert_eq!(pad.active_latch_mask(), 0b0000_0001);
        pad.evict_expired(50, 30);
        assert_eq!(pad.active_latch_mask(), 0);

        let mut habits = EntityHabitCache::default();
        let c1 = habits.observe_telegraph(99, 400, 120, 600);
        assert_eq!(c1.observations, 1);
        let c2 = habits.observe_telegraph(99, 360, 120, 640);
        assert_eq!(c2.observations, 2);
        assert_eq!(c2.startup_ms, 390);

        let phaser = InputBufferPhaser::default();
        assert_eq!(phaser.schedule_dispatch_ms(1_000, 1_300, 1.0), 1_235);
        assert_eq!(phaser.schedule_dispatch_ms(1_000, 1_100, 0.0), 1_165);
    }
}
