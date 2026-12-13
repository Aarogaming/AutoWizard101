#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `gamer_cognition`: "Default Gamer" cognitive funnel, first-person `EgocentricFrame` Umwelt,
//! 60 Hz Homeostatic `ValenceState` Governor, Guided-NPC Main Character Energy (`ProtagonistDrive`,
//! `DirectorCue`, Smart Objects, Hero Gaze), Brooks' Subsumption Arbiter, Albus's 1975 CMAC
//! Cerebellum, and 1980s IMM Fire-Control Lead Solver (`PROP-GAMER-MARKOV-BRAIN-01`,
//! `PROP-EGOCENTRIC-UMWELT-01`, `PROP-VALENCE-GOVERNOR-01`, `PROP-PROTAGONIST-MCE-01`,
//! `PROP-UMWELT-VFS-CEREBELLUM-01`).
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

/// Autonomy leash governing how much initiative Maelstrom may take outside the main spline
/// (`PROP-PROTAGONIST-MCE-01`, `PROP-EPISTEMIC-GAMEMASTER-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutonomyTier {
    /// Strict Soldier: executes compiled `JobCardSpec` stages verbatim; zero side-room freelancing.
    StrictScript,
    /// Guided Companion: follows active spline/human lead; pitches side-quests as non-blocking toasts.
    #[default]
    GuidedNpc,
    /// Micro-Autonomy Explorer: auto-accepts bounded low-hazard detours within `CuriosityAllowance`.
    TetheredExplorer,
    /// Main Character Energy: full GOAP + curiosity initiative across prep, loot, tempo, and curriculum.
    ProtagonistMce,
}

/// High-level squad/director tactical bark issued without cancelling the active `JobCardSpec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarkIntent {
    /// Pause forward advance; heal, reload, buff, and sort inventory clutter.
    HoldAndPrep,
    /// Boost tempo/initiative weight; commit ready cooldowns to clear fast.
    PressAdvantage,
    /// Prioritize nearby Smart Object affordances (chests, reagents, workbenches) in local room.
    SweepAndLoot,
    /// Break combat cleanly back to the last verified safe SLAM/breadcrumb anchor.
    DisengageToSafe,
}

/// Real-time operator "Director Cue" on the Hypervisor Glass (`Alt+Click` spatial ping or voice bark)
/// woven into active protagonist planning without resetting the overarching mission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectorCue {
    /// Context-sensitive body-relative polar spatial ping (`dist_norm_q16`, `yaw_q15`, `urgent`).
    ContextualPing {
        /// Normalized polar range `[0..65535]`.
        dist_norm_q16: u16,
        /// Body-relative yaw bearing in `Q0.15` (`-32768..=32767` maps `[-PI, +PI]`).
        yaw_q15: i16,
        /// `true` on double-ping (`"Danger / Evade immediately"`).
        urgent: bool,
    },
    /// Temporary tactical stance bark (`HoldAndPrep`, `PressAdvantage`, `SweepAndLoot`, `DisengageToSafe`).
    TacticalBark(BarkIntent),
    /// Dynamic adjustment of Maelstrom's autonomy leash.
    SetAutonomyLeash(AutonomyTier),
}

/// Homeostatic protagonist "needs" bars driving self-directed prep and anti-statue momentum
/// between combat encounters (`PROP-PROTAGONIST-MCE-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtagonistHomeostasis {
    /// `0..=65535`: high when ammo/pips low, buffs expired, or out-of-combat HP < 95%.
    pub combat_readiness_deficit_q16: u16,
    /// `0..=65535`: high when inventory bags are cluttered, quest turn-ins wait, or durability drops.
    pub logistics_clutter_q16: u16,
    /// `0..=65535`: rises during dead-air idle (`Anti-Statue Drive`) to unlock scouting/prep decks.
    pub narrative_momentum_urge_q16: u16,
}

impl ProtagonistHomeostasis {
    /// hot_path
    ///
    /// Advances `narrative_momentum_urge_q16` (`Anti-Statue Drive`): rises smoothly over `~3 s`
    /// (`+22` Q16 units/ms) whenever `objective_progress_delta == 0` and no human focus hold is
    /// active, and resets cleanly whenever objective progress advances.
    pub fn step_dead_air_stagnation(
        &mut self,
        objective_progress_delta: i32,
        human_focus_active: bool,
        dt_ms: u32,
    ) -> u16 {
        if human_focus_active || objective_progress_delta > 0 {
            self.narrative_momentum_urge_q16 /= 2;
        } else {
            let rise = dt_ms.saturating_mul(22).min(u32::from(u16::MAX)) as u16;
            self.narrative_momentum_urge_q16 =
                self.narrative_momentum_urge_q16.saturating_add(rise);
        }
        self.narrative_momentum_urge_q16
    }
}

/// *The Sims* / *Halo*-style environmental or UI Smart Object broadcasting its homeostatic payoff
/// vector (`PROP-PROTAGONIST-MCE-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartObjectAdvertisement {
    /// Deterministic entity, chest, workbench, cover pillar, or UI widget ID.
    pub object_id: u32,
    /// Expected health/mana/readiness restoration `[0..=65535]`.
    pub vitality_gain_q16: u16,
    /// Expected loot/economy yield `[0..=65535]`.
    pub loot_yield_q16: u16,
    /// Expected inventory/clutter reduction `[0..=65535]`.
    pub clutter_relief_q16: u16,
    /// Direct main-quest progression payoff `[0..=65535]`.
    pub quest_progress_q16: u16,
    /// Local hazard exposure cost `[0..=65535]`.
    pub hazard_cost_q16: u16,
}

/// hot_path
///
/// Scores a [`SmartObjectAdvertisement`] against current [`ProtagonistHomeostasis`] deficits and
/// [`IntentAllocation`] weights in `0..=65535` (`0` heap allocations).
#[must_use]
pub fn score_smart_object_utility_q16(
    ad: &SmartObjectAdvertisement,
    needs: &ProtagonistHomeostasis,
    intent: IntentAllocation,
) -> u16 {
    let surv_w = (intent.survival.clamp(0.0, 1.0) * 1024.0) as u64;
    let greed_w = (intent.yield_greed.clamp(0.0, 1.0) * 1024.0) as u64;
    let speed_w = (intent.speed.clamp(0.0, 1.0) * 1024.0) as u64;

    let vit_term =
        (u64::from(ad.vitality_gain_q16) * u64::from(needs.combat_readiness_deficit_q16)) >> 16;
    let clut_term =
        (u64::from(ad.clutter_relief_q16) * u64::from(needs.logistics_clutter_q16)) >> 16;
    let loot_term = (u64::from(ad.loot_yield_q16) * greed_w) >> 10;
    let quest_term = ((u64::from(ad.quest_progress_q16) * speed_w) >> 10)
        + ((u64::from(ad.quest_progress_q16) * u64::from(needs.narrative_momentum_urge_q16)) >> 17);

    let gross = ((vit_term * surv_w) >> 10)
        .saturating_add(clut_term)
        .saturating_add(loot_term)
        .saturating_add(quest_term);
    let penalty = (u64::from(ad.hazard_cost_q16) * (surv_w + 256)) >> 10;
    gross.saturating_sub(penalty).min(u64::from(u16::MAX)) as u16
}

/// hot_path
///
/// Computes "Hero Gaze" cinematic camera framing (`(gaze_lead_yaw_rad, target_pitch_norm)`):
/// leads body rotation by `lookahead_ms` (`150–250 ms` clamped) and frames pitch at the upper-center
/// golden-ratio horizon bias (`+0.118`) unless tracking an explicit point-of-interest elevation.
#[must_use]
pub fn compute_hero_gaze_lead(
    body_turn_rate_rad_s: f32,
    lookahead_ms: f32,
    poi_elevation_norm: Option<f32>,
) -> (f32, f32) {
    /// Golden-ratio upper-center horizon framing offset (`0.618 - 0.500 = +0.118`).
    const GOLDEN_HORIZON_PITCH_BIAS: f32 = 0.118;
    let lead_s = (lookahead_ms.clamp(120.0, 300.0)) * 0.001;
    let lead_yaw = (body_turn_rate_rad_s * lead_s)
        .clamp(-core::f32::consts::FRAC_PI_3, core::f32::consts::FRAC_PI_3);
    let pitch = match poi_elevation_norm {
        Some(elev) if elev.is_finite() => {
            (0.65 * elev + 0.35 * GOLDEN_HORIZON_PITCH_BIAS).clamp(-0.85, 0.85)
        }
        _ => GOLDEN_HORIZON_PITCH_BIAS,
    };
    (lead_yaw, pitch)
}

/// hot_path
///
/// Scores risk-adjusted protagonist initiative (`0..=65535`), preventing cowardly pillar-hiding
/// paralysis by adding `tempo_bonus_q16` whenever survival cushion (`TTF > TTR`) holds and
/// `propagated_hazard_q16` sits below the lethal veto ceiling (`42_000` ≈ `0.64`).
#[must_use]
pub fn score_risk_adjusted_initiative_q16(
    base_reward_q16: u16,
    propagated_hazard_q16: u16,
    survival_cushion_ok: bool,
    tempo_bonus_q16: u16,
) -> u16 {
    const LETHAL_HAZARD_CEILING_Q16: u16 = 42_000;
    if !survival_cushion_ok || propagated_hazard_q16 >= LETHAL_HAZARD_CEILING_Q16 {
        return base_reward_q16.saturating_sub(propagated_hazard_q16);
    }
    let discounted_hazard = propagated_hazard_q16 / 2;
    base_reward_q16
        .saturating_add(tempo_bonus_q16)
        .saturating_sub(discounted_hazard)
}

/// Priority tiers for Rodney Brooks' 1986 Subsumption Architecture motor bus
/// (`PROP-UMWELT-VFS-CEREBELLUM-01`), ordered `0` (highest hardware reflex) to `4` (lowest prep/curiosity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SubsumptionLayer {
    /// Layer 0: Immediate cliff, AoE damage-floor, or `keep_out` evasion reflex.
    Layer0SurvivalReflex = 0,
    /// Layer 1: Human operator urgent spatial ping or `DisengageToSafe` director bark.
    Layer1DirectorCue = 1,
    /// Layer 2: Active combat telegraph counter or Markov hazard veto maneuver.
    Layer2TacticalMarkov = 2,
    /// Layer 3: Main `JobCardSpec` GOAP stage traversal / objective actuation.
    Layer3MainJobGoap = 3,
    /// Layer 4: Epistemic curiosity side-quest or dead-air protagonist housekeeping.
    Layer4CuriosityAndPrep = 4,
}

/// hot_path
///
/// Arbitrates competing `(SubsumptionLayer, active, proposal)` wires in $O(N)$ with zero heap
/// allocations: the lowest-numbered active [`SubsumptionLayer`] physically subsumes all higher wires.
#[must_use]
pub fn subsumption_arbitrate_index(wires: &[(SubsumptionLayer, bool)]) -> Option<usize> {
    let mut best: Option<(SubsumptionLayer, usize)> = None;
    let mut idx = 0usize;
    while idx < wires.len() {
        let (layer, active) = wires[idx];
        if active {
            match best {
                None => best = Some((layer, idx)),
                Some((prev_layer, _)) if layer < prev_layer => best = Some((layer, idx)),
                _ => {}
            }
        }
        idx += 1;
    }
    best.map(|(_, i)| i)
}

/// Albus's 1975 Cerebellar Model Articulation Controller (`CMAC`): fixed `512-byte` (`4` coarse-coded
/// overlapping hash tiles × `64` cells in `i16` `Q8.7` fixed-point) online cerebellar motor residual
/// learner (`PROP-UMWELT-VFS-CEREBELLUM-01`).
///
/// Local updates to high-speed drift cells never cause catastrophic forgetting in low-speed walking cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbusCmac4Tile {
    /// Four overlapping coarse-coded `64`-cell (`2 × 32`) weight tables (`Q8.7` fixed-point, `128 == 1.0`).
    weights_q7: [[[i16; 32]; 2]; 4],
}

impl Default for AlbusCmac4Tile {
    fn default() -> Self {
        Self {
            weights_q7: [[[0; 32]; 2]; 4],
        }
    }
}

impl AlbusCmac4Tile {
    /// hot_path
    #[inline]
    const fn tile_cell_index(tile: usize, x_q15: i16, y_q15: i16) -> usize {
        // Offset each tile by `2048` Q15 units (`1/16` full scale) so receptive fields overlap smoothly.
        let shift = (tile as i32) * 2_048;
        let bx = (((x_q15 as i32) + 32_768 + shift) >> 13) & 7;
        let by = (((y_q15 as i32) + 32_768 + shift) >> 13) & 7;
        ((bx << 3) | by) as usize & 63
    }

    /// hot_path
    ///
    /// Evaluates the sum of the 4 active coarse-coded cerebellar tiles in `Q8.7` (`128 == 1.0`).
    #[must_use]
    pub fn predict_q7(&self, state_x_q15: i16, state_y_q15: i16) -> i16 {
        let mut sum = 0i32;
        let mut t = 0usize;
        while t < 4 {
            let idx = Self::tile_cell_index(t, state_x_q15, state_y_q15);
            sum += i32::from(self.weights_q7[t][idx >> 5][idx & 31]);
            t += 1;
        }
        sum.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    }

    /// hot_path
    ///
    /// Performs one bounded LMS cerebellar update (`target_q7 - predicted_q7`) split evenly across
    /// the 4 active receptive-field cells (`learning_shift` `2` = `0.25` step split across 4 tiles).
    pub fn train_lms_q7(
        &mut self,
        state_x_q15: i16,
        state_y_q15: i16,
        target_q7: i16,
        learning_shift: u8,
    ) -> i16 {
        let pred = self.predict_q7(state_x_q15, state_y_q15);
        let err = i32::from(target_q7) - i32::from(pred);
        let shift = u32::from(learning_shift.min(6)) + 2; // `/ 4` across 4 tiles
        let mut delta = err >> shift;
        if delta == 0 && err != 0 {
            delta = if err > 0 { 1 } else { -1 };
        }
        let mut t = 0usize;
        while t < 4 {
            let idx = Self::tile_cell_index(t, state_x_q15, state_y_q15);
            let bank = idx >> 5;
            let slot = idx & 31;
            let updated = (i32::from(self.weights_q7[t][bank][slot]) + delta)
                .clamp(i32::from(i16::MIN / 4), i32::from(i16::MAX / 4))
                as i16;
            self.weights_q7[t][bank][slot] = updated;
            t += 1;
        }
        self.predict_q7(state_x_q15, state_y_q15)
    }
}

/// Kinematic maneuver hypothesis tracked by [`ImmTargetLeadTracker`] (1980s Fighter/Naval IMM Filter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImmManeuverMode {
    /// Target maintains steady angular bearing velocity.
    ConstantVelocity,
    /// Target is braking/decelerating into a turn or stop.
    Decelerating,
    /// Target triggered startup telegraph frames and is lunging (`2.2x` burst velocity).
    TelegraphLunging,
}

/// 3-Model Interacting Multiple Model (`IMM`) Fire-Control Lead Solver
/// (`PROP-UMWELT-VFS-CEREBELLUM-01`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ImmTargetLeadTracker {
    /// Smoothed bearing angle in radians.
    pub bearing_rad: f32,
    /// Smoothed angular velocity (`rad/s`).
    pub angular_vel_rad_s: f32,
    /// Smoothed angular acceleration (`rad/s^2`).
    pub angular_accel_rad_s2: f32,
    /// Dominant kinematic hypothesis selected on the latest observation.
    pub dominant_mode: Option<ImmManeuverMode>,
}

impl ImmTargetLeadTracker {
    /// hot_path
    ///
    /// Updates kinematic estimates from a fresh target bearing (`dt_s > 0`) and returns the
    /// fire-control intercept lead angle (`radians`) at `time_of_flight_s` ahead.
    pub fn update_and_solve_lead_rad(
        &mut self,
        observed_bearing_rad: f32,
        dt_s: f32,
        telegraph_startup_active: bool,
        time_of_flight_s: f32,
    ) -> f32 {
        let safe_dt = dt_s.clamp(0.004, 0.500);
        let raw_vel = (observed_bearing_rad - self.bearing_rad) / safe_dt;
        let vel = 0.65 * raw_vel + 0.35 * self.angular_vel_rad_s;
        let accel = ((vel - self.angular_vel_rad_s) / safe_dt).clamp(-25.0, 25.0);

        self.bearing_rad = observed_bearing_rad;
        self.angular_vel_rad_s = vel;
        self.angular_accel_rad_s2 = 0.5 * accel + 0.5 * self.angular_accel_rad_s2;

        let mode = if telegraph_startup_active {
            ImmManeuverMode::TelegraphLunging
        } else if self.angular_vel_rad_s * self.angular_accel_rad_s2 < -0.15 {
            ImmManeuverMode::Decelerating
        } else {
            ImmManeuverMode::ConstantVelocity
        };
        self.dominant_mode = Some(mode);

        let tof = time_of_flight_s.clamp(0.0, 1.5);
        let predicted = match mode {
            ImmManeuverMode::ConstantVelocity => self.bearing_rad + self.angular_vel_rad_s * tof,
            ImmManeuverMode::Decelerating => {
                self.bearing_rad
                    + self.angular_vel_rad_s * tof
                    + 0.5 * self.angular_accel_rad_s2 * tof * tof
            }
            ImmManeuverMode::TelegraphLunging => {
                self.bearing_rad + (self.angular_vel_rad_s * 2.2) * tof
            }
        };
        predicted.clamp(-core::f32::consts::PI, core::f32::consts::PI)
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

    #[test]
    fn protagonist_mce_smart_objects_hero_gaze_subsumption_cmac_and_imm_lead_work() {
        // 1. Dead-air Anti-Statue momentum rises over 3s idle and resets on progress.
        let mut needs = ProtagonistHomeostasis {
            combat_readiness_deficit_q16: 40_000,
            logistics_clutter_q16: 50_000,
            narrative_momentum_urge_q16: 0,
        };
        let urge = needs.step_dead_air_stagnation(0, false, 2_000);
        assert!(urge >= 40_000);

        // 2. Smart Object scoring prefers clutter-clearing anvil when bags are full & hazard is 0.
        let anvil = SmartObjectAdvertisement {
            object_id: 1,
            vitality_gain_q16: 0,
            loot_yield_q16: 0,
            clutter_relief_q16: 55_000,
            quest_progress_q16: 5_000,
            hazard_cost_q16: 0,
        };
        let dangerous_chest = SmartObjectAdvertisement {
            object_id: 2,
            vitality_gain_q16: 0,
            loot_yield_q16: 20_000,
            clutter_relief_q16: 0,
            quest_progress_q16: 0,
            hazard_cost_q16: 50_000,
        };
        assert!(
            score_smart_object_utility_q16(&anvil, &needs, IntentAllocation::default())
                > score_smart_object_utility_q16(
                    &dangerous_chest,
                    &needs,
                    IntentAllocation::default()
                )
        );

        // 3. Hero Gaze leads body yaw and biases pitch to golden horizon (+0.118).
        let (lead_yaw, pitch) = compute_hero_gaze_lead(1.0, 200.0, None);
        assert!((lead_yaw - 0.20).abs() < 1e-4);
        assert!((pitch - 0.118).abs() < 1e-4);

        // 4. Risk-adjusted initiative rewards tempo when TTF cushion holds, vetoes when lethal.
        let bold = score_risk_adjusted_initiative_q16(20_000, 10_000, true, 12_000);
        let vetoed = score_risk_adjusted_initiative_q16(20_000, 48_000, true, 12_000);
        assert!(bold > 25_000);
        assert_eq!(vetoed, 0);

        // 5. Brooks' Subsumption: Layer-0 survival reflex subsumes Layer-3 GOAP wire.
        let winner = subsumption_arbitrate_index(&[
            (SubsumptionLayer::Layer3MainJobGoap, true),
            (SubsumptionLayer::Layer0SurvivalReflex, true),
            (SubsumptionLayer::Layer4CuriosityAndPrep, true),
        ]);
        assert_eq!(winner, Some(1));

        // 6. Albus's 4-Tile CMAC learns local steering correction without corrupting distant regime.
        let mut cmac = AlbusCmac4Tile::default();
        assert_eq!(cmac.predict_q7(-24_000, -24_000), 0);
        for _ in 0..8 {
            let _ = cmac.train_lms_q7(20_000, 20_000, 64, 1);
        }
        assert!(cmac.predict_q7(20_000, 20_000) >= 48);
        // Distant slow-walk corner (-24_000, -24_000) untouched (`0` catastrophic forgetting!).
        assert_eq!(cmac.predict_q7(-24_000, -24_000), 0);

        // 7. IMM Fire-Control Lead Solver switches immediately on startup telegraph lunge.
        let mut imm = ImmTargetLeadTracker::default();
        let _ = imm.update_and_solve_lead_rad(0.10, 0.10, false, 0.25);
        let normal_lead = imm.update_and_solve_lead_rad(0.20, 0.10, false, 0.25);
        let lunge_lead = imm.update_and_solve_lead_rad(0.30, 0.10, true, 0.25);
        assert_eq!(imm.dominant_mode, Some(ImmManeuverMode::TelegraphLunging));
        assert!(lunge_lead > normal_lead);
    }
}
