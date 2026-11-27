//! `combat_turn_evaluator`: Turn-based card selection, pip arithmetic, and target arbitration.
//!
//! Evaluates candidate cards in hand against available regular/power pips, blade/trap
//! damage multipliers, and enemy health pools to determine the mathematically optimal
//! combat action within the 30-second decision window.
//!
//! Adheres strictly to `Facts ≠ Authority ≠ Actions`.
//!
//! ## Resolution-order facts corroborated against the installed client
//!
//! A 2026-11-21 offline, read-only decompilation of the reviewed client binary (see
//! `docs/W101_CLIENT_DECOMPILATION_20261121.md`; no code was copied, only method names
//! and their declared order) confirmed this evaluator's damage pipeline was missing two
//! real mechanics, both named as distinct steps in `CombatResolver`/`CombatSpellEffects`
//! ahead of where a final hit lands: `ProcessEquipmentEffectWards`/`ProcessWards`/
//! `ProcessMultiroundWards` (a depleting damage-absorption shield, mechanically distinct
//! from the flat `school_resistance` stat already modeled here) and
//! `ProcessCriticalHitEffect` (a chance-based damage bonus). Both are now modeled below
//! as `estimate_damage` inputs — wards on the target, critical hit on the evaluator
//! (gear-based, same as `gear_damage_multiplier`) — as an *expected-value* estimate, not
//! a guaranteed roll. No exact formula, percentage, or threshold was recovered from the
//! decompile; only that these are real, separate resolution steps. Treat the numbers a
//! caller supplies for wards/crit as its own estimate, the same way `gear_damage_multiplier`
//! already is.

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Magic schools in Wizard101.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MagicSchool {
    Fire,
    Ice,
    Storm,
    Myth,
    Life,
    Death,
    Balance,
    Sun,
    Star,
    Moon,
    Shadow,
}

impl MagicSchool {
    /// Array index for Archmastery school pips at `PipState + 0x48`.
    pub fn school_pip_index(&self) -> Option<usize> {
        match self {
            MagicSchool::Fire => Some(0),
            MagicSchool::Ice => Some(1),
            MagicSchool::Storm => Some(2),
            MagicSchool::Myth => Some(3),
            MagicSchool::Life => Some(4),
            MagicSchool::Death => Some(5),
            MagicSchool::Balance => Some(6),
            _ => None,
        }
    }
}

/// Spell functionality category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellCardType {
    DamageSingle,
    DamageAoE,
    DamageOverTime,
    BladeSelf,
    TrapEnemy,
    HealSelf,
    ShieldSelf,
    EnchantDamage,
}

/// Boss cheat trigger condition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CheatTriggerCondition {
    RoundNumber { modulo: u32, offset: u32 },
    SpellCastType(SpellCardType),
    HealthThreshold { ratio: f64 },
    PlayerCount { count: usize },
    LateJoiner,
}

/// Interrupt execution phase within a round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CheatInterruptPhase {
    StartOfRound,
    ImmediateReaction,
    EndOfRound,
    PassiveAura,
}

/// Scripted interrupt effect executed by a boss cheat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CheatEffect {
    CastSpell {
        spell_name: String,
        target_pedestal: usize,
    },
    ApplyAura {
        aura_name: String,
    },
    RemoveCharms,
    RemoveWards,
    ForceDiscardHand,
    InterruptStun,
}

/// Tactical counter-constraint imposed on the player's turn evaluator.
///
/// Every variant except `CapDamagePerHit` is aggregated across all living enemies and applies to the
/// whole turn, not only to the enemy that carries it. `CapDamagePerHit` clamps estimates against the
/// carrying enemy only, and a cap of zero or less is ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CounterConstraint {
    ForbidTraps,
    ForbidBlades,
    RequireDamageOverTime,
    CapDamagePerHit(f64),
    ForbidHealing,
}

/// Declarative Boss Cheat Rule representing a scripted encounter mechanic.
///
/// Only `counter_constraint` is read by `CombatTurnEvaluator`, and it applies for as long as the enemy
/// carrying the rule is alive. `trigger`, `phase` and `effect` are descriptive data that nothing
/// evaluates, so a rule never switches on or off by round, health, player count or phase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BossCheatRule {
    pub name: String,
    pub trigger: CheatTriggerCondition,
    pub phase: CheatInterruptPhase,
    pub effect: CheatEffect,
    pub counter_constraint: Option<CounterConstraint>,
}

impl BossCheatRule {
    pub fn new(
        name: impl Into<String>,
        trigger: CheatTriggerCondition,
        phase: CheatInterruptPhase,
        effect: CheatEffect,
    ) -> Self {
        Self {
            name: name.into(),
            trigger,
            phase,
            effect,
            counter_constraint: None,
        }
    }

    pub fn with_counter_constraint(mut self, constraint: CounterConstraint) -> Self {
        self.counter_constraint = Some(constraint);
        self
    }
}

/// Spellement upgrade path branch.
///
/// In Wizard101 (`TieredSpellTemplate.cpp`), spellements fork into two discrete branching paths:
/// - `PathA`: Primary / PvE line (increased damage, accuracy, self-buffs, standard upgrades)
/// - `PathB`: Utility / PvP line (gambits, blade/ward removal, alternative damage types, conditional triggers)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellementPath {
    PathA,
    PathB,
}

/// Spellement upgrade tier and path metadata.
///
/// Grounded in `TieredSpellManager` and `CombatPlanningPhaseWindow::SendCombatMove` (all-matched-decompiled.c L64258),
/// which serializes `SelectedTieredSpellID` into `MSG_COMBATMOVE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellementTier {
    pub tier: u8,
    pub path: SpellementPath,
    pub tiered_spell_id: u32,
}

impl SpellementTier {
    pub const fn new(tier: u8, path: SpellementPath, tiered_spell_id: u32) -> Self {
        Self {
            tier,
            path,
            tiered_spell_id,
        }
    }
}

/// Candidate spell card in hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatCardCandidate {
    pub slot_index: usize,
    pub name: String,
    pub school: MagicSchool,
    pub pip_cost: u32,
    pub shadow_pip_cost: u32,
    pub school_pip_cost: u32,
    pub card_type: SpellCardType,
    pub base_damage: f64,
    pub buff_percentage: f64,
    pub heal_amount: f64,
    pub is_pet_will_cast: bool,
    pub spellement_tier: Option<SpellementTier>,
}

impl CombatCardCandidate {
    pub fn new(
        slot_index: usize,
        name: impl Into<String>,
        school: MagicSchool,
        pip_cost: u32,
        card_type: SpellCardType,
    ) -> Self {
        Self {
            slot_index,
            name: name.into(),
            school,
            pip_cost,
            shadow_pip_cost: 0,
            school_pip_cost: 0,
            card_type,
            base_damage: 0.0,
            buff_percentage: 0.0,
            heal_amount: 0.0,
            is_pet_will_cast: false,
            spellement_tier: None,
        }
    }

    pub fn with_damage(mut self, base_damage: f64) -> Self {
        self.base_damage = base_damage.max(0.0);
        self
    }

    pub fn with_buff(mut self, buff_percentage: f64) -> Self {
        self.buff_percentage = buff_percentage.max(0.0);
        self
    }

    pub fn with_heal(mut self, heal_amount: f64) -> Self {
        self.heal_amount = heal_amount.max(0.0);
        self
    }

    pub fn with_school_pip_cost(mut self, cost: u32) -> Self {
        self.school_pip_cost = cost;
        self
    }

    pub fn as_pet_will_cast(mut self) -> Self {
        self.is_pet_will_cast = true;
        self
    }

    pub fn with_spellement_tier(
        mut self,
        tier: u8,
        path: SpellementPath,
        tiered_spell_id: u32,
    ) -> Self {
        self.spellement_tier = Some(SpellementTier::new(tier, path, tiered_spell_id));
        self
    }

    pub fn tiered_spell_id(&self) -> Option<u32> {
        self.spellement_tier.as_ref().map(|st| st.tiered_spell_id)
    }

    pub fn is_spellement(&self) -> bool {
        self.spellement_tier.is_some()
    }
}

/// Continuous shadow pip accumulation telemetry grounded in `CombatParticipant::CheckShadowPip` (combat-quest-decompiled.c L2419).
/// Offsets from descriptor at `CombatParticipant + 0x148`:
/// - `+0x3EC`: Base generation rate (`float`)
/// - `+0x3F0`: Rating modifier (`float`)
/// - `+0x3F4`: Accumulated gauge progress (`float`)
/// - `+0x3F8`: Gauge threshold (`float`)
/// - `+0x3FC`: Discrete shadow pips count (`int32_t`)
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ShadowPipGauge {
    pub base_generation_rate: f32,
    pub rating_modifier: f32,
    pub accumulated_progress: f32,
    pub threshold: f32,
    pub discrete_shadow_pips: u32,
}

impl ShadowPipGauge {
    pub fn new(accumulated_progress: f32, threshold: f32, discrete_shadow_pips: u32) -> Self {
        Self {
            base_generation_rate: 0.0,
            rating_modifier: 0.0,
            accumulated_progress,
            threshold,
            discrete_shadow_pips,
        }
    }

    /// Fractional progress towards the next shadow pip (0.0 to 1.0).
    pub fn progress_ratio(&self) -> f32 {
        if self.threshold <= 0.0 {
            0.0
        } else {
            (self.accumulated_progress / self.threshold).clamp(0.0, 1.0)
        }
    }

    /// Evaluates if a shadow pip is ready or will be awarded on next tick.
    pub fn will_generate_next_round(&self) -> bool {
        let effective_rate = (self.rating_modifier + self.base_generation_rate).max(0.0);
        (self.accumulated_progress + effective_rate) >= self.threshold
    }
}

/// Dynamic pip pool available for the current combat turn.
/// Corresponds to `CombatParticipant_PipState` at `CombatParticipant + 0x98`:
/// - Regular pips: `uint8_t` at `+0x50`
/// - Power pips: `uint8_t` at `+0x51`
/// - Shadow pips: `uint8_t` at `+0x52` (or discrete count at `shadow_descriptor + 0x3FC`)
/// - Archmastery school pips: 7-element array at `PipState + 0x48`
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CombatPips {
    pub regular_pips: u32,
    pub power_pips: u32,
    pub shadow_pips: u32,
    pub school_pips: [u8; 7],
    pub shadow_gauge: Option<ShadowPipGauge>,
}

impl CombatPips {
    pub fn new(regular_pips: u32, power_pips: u32, shadow_pips: u32) -> Self {
        Self {
            regular_pips,
            power_pips,
            shadow_pips,
            school_pips: [0; 7],
            shadow_gauge: None,
        }
    }

    pub fn with_shadow_gauge(mut self, gauge: ShadowPipGauge) -> Self {
        self.shadow_pips = gauge.discrete_shadow_pips;
        self.shadow_gauge = Some(gauge);
        self
    }

    pub fn with_school_pip(mut self, school: MagicSchool, count: u8) -> Self {
        if let Some(idx) = school.school_pip_index() {
            self.school_pips[idx] = count;
        }
        self
    }

    pub fn get_school_pips(&self, school: MagicSchool) -> u8 {
        school
            .school_pip_index()
            .map(|idx| self.school_pips[idx])
            .unwrap_or(0)
    }

    pub fn total_school_pips(&self) -> u32 {
        self.school_pips.iter().map(|&c| c as u32).sum()
    }

    /// Computes effective pip capacity for a given card school relative to player primary school
    /// and active Archmastery school pips.
    pub fn effective_pips(&self, card_school: MagicSchool, player_school: MagicSchool) -> u32 {
        let same_school = card_school == player_school;
        let doubled_school_pips = if same_school {
            self.total_school_pips()
        } else {
            u32::from(self.get_school_pips(card_school))
        };
        self.regular_pips
            .saturating_add(self.power_pips)
            .saturating_add(if same_school { self.power_pips } else { 0 })
            .saturating_add(self.total_school_pips())
            .saturating_add(doubled_school_pips)
    }

    /// Evaluates if a candidate card can be afforded this turn.
    pub fn can_afford(&self, card: &CombatCardCandidate, player_school: MagicSchool) -> bool {
        if card.shadow_pip_cost > self.shadow_pips
            || card.school_pip_cost > u32::from(self.get_school_pips(card.school))
        {
            return false;
        }
        let mut remaining = *self;
        if let Some(index) = card.school.school_pip_index() {
            // Reserve the dedicated school cost before valuing pips for the
            // regular cost. A single pip cannot fund both requirements.
            remaining.school_pips[index] -= card.school_pip_cost as u8;
        }
        remaining.effective_pips(card.school, player_school) >= card.pip_cost
    }

    /// Evaluates pip conversion at capacity grounded in `Duel::UpdateOnePip` (0x1420c5c60).
    /// "max pips! regular pip to power pip Pip conversion roll: %.2f chance: %.2f"
    /// If total pips >= 7 and regular_pips > 0, attempts to convert 1 regular pip to 1 power pip.
    pub fn try_pip_conversion(&mut self, conversion_chance: f64, roll: f64) -> bool {
        let total_pips = self.regular_pips + self.power_pips + self.total_school_pips();
        if total_pips >= 7 && self.regular_pips > 0 && roll <= conversion_chance {
            self.regular_pips -= 1;
            self.power_pips += 1;
            true
        } else {
            false
        }
    }
}

/// Shadow magic transformation & backlash tracking grounded in
/// `CombatParticipant::AddBacklash` (0x142093820) and `CombatParticipant::GetTurnsUntilBacklashDamage`.
///
/// Backlash is an integer percentage (0..100) tracked at `CombatParticipant + 0x2DC`.
/// Casting favored spells reduces backlash (`AddBacklash(participant, -amount)`);
/// casting unfavorable spells increases backlash.
/// When turns until backlash reach 0, backlash damage is applied as `% of max health`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ShadowTransformationState {
    pub is_transformed: bool,
    pub backlash_percent: u32,
    pub turns_remaining: u32,
}

impl ShadowTransformationState {
    pub fn new(turns_duration: u32, initial_backlash: u32) -> Self {
        Self {
            is_transformed: true,
            backlash_percent: initial_backlash.min(100),
            turns_remaining: turns_duration,
        }
    }

    /// Adds or subtracts backlash delta (clamped to 0..100).
    pub fn adjust_backlash(&mut self, delta: i32) {
        let current = self.backlash_percent as i32;
        self.backlash_percent = (current + delta).clamp(0, 100) as u32;
    }

    /// Advances turn round; returns Some(damage_percent) if transformation expired and backlash explodes.
    pub fn advance_turn(&mut self) -> Option<u32> {
        if !self.is_transformed {
            return None;
        }
        if self.turns_remaining <= 1 {
            self.is_transformed = false;
            let final_backlash = self.backlash_percent;
            self.backlash_percent = 0;
            self.turns_remaining = 0;
            Some(final_backlash)
        } else {
            self.turns_remaining -= 1;
            None
        }
    }

    /// Estimates lethal self-damage risk from backlash explosion.
    pub fn calculate_backlash_damage(&self, max_health: f64) -> f64 {
        Self::damage_for_backlash(self.backlash_percent, max_health)
    }

    /// Calculates backlash damage from a given backlash percentage and max health.
    pub fn damage_for_backlash(backlash_percent: u32, max_health: f64) -> f64 {
        (max_health * (backlash_percent as f64) / 100.0).floor()
    }
}

/// Tracked combatant state on a pedestal (enemy 0..3 or ally 4..7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatantState {
    pub pedestal_index: usize,
    pub name: String,
    pub school: MagicSchool,
    pub current_health: f64,
    pub max_health: f64,
    pub is_alive: bool,
    pub blades: Vec<f64>,
    pub traps: Vec<f64>,
    pub wards: Vec<f64>,
    pub school_resistance: f64,
    pub critical_block_chance: f64,
    pub cheats: Vec<BossCheatRule>,
    pub shadow_transformation: Option<ShadowTransformationState>,
}

impl CombatantState {
    pub fn new(
        pedestal_index: usize,
        name: impl Into<String>,
        school: MagicSchool,
        health: f64,
    ) -> Self {
        Self {
            pedestal_index,
            name: name.into(),
            school,
            current_health: health.max(0.0),
            max_health: health.max(1.0),
            is_alive: health > 0.0,
            blades: Vec::new(),
            traps: Vec::new(),
            wards: Vec::new(),
            school_resistance: 0.0,
            critical_block_chance: 0.0,
            cheats: Vec::new(),
            shadow_transformation: None,
        }
    }

    pub fn with_shadow_transformation(mut self, transformation: ShadowTransformationState) -> Self {
        self.shadow_transformation = Some(transformation);
        self
    }

    pub fn with_max_health(mut self, max_health: f64) -> Self {
        self.max_health = max_health.max(1.0);
        self
    }

    pub fn with_traps(mut self, traps: Vec<f64>) -> Self {
        self.traps = traps;
        self
    }

    pub fn with_critical_block(mut self, block: f64) -> Self {
        self.critical_block_chance = block.clamp(0.0, 1.0);
        self
    }

    /// Depleting damage-absorption shields (e.g. a "-50% Ward"), mechanically distinct
    /// from `school_resistance`: a ward is consumed by use in the real game, a permanent
    /// resistance stat is not. This estimator does not track ward depletion across turns;
    /// each call to `estimate_damage` treats every listed ward as still active.
    pub fn with_wards(mut self, wards: Vec<f64>) -> Self {
        self.wards = wards;
        self
    }

    pub fn with_blades(mut self, blades: Vec<f64>) -> Self {
        self.blades = blades;
        self
    }

    pub fn with_resistance(mut self, resist: f64) -> Self {
        self.school_resistance = resist.clamp(-1.0, 1.0);
        self
    }

    pub fn with_cheat(mut self, cheat: BossCheatRule) -> Self {
        self.cheats.push(cheat);
        self
    }

    pub fn with_cheats(mut self, cheats: Vec<BossCheatRule>) -> Self {
        self.cheats = cheats;
        self
    }

    pub fn health_ratio(&self) -> f64 {
        if self.max_health <= 0.0 {
            0.0
        } else {
            self.current_health / self.max_health
        }
    }
}

/// Evaluator decision output for the turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CombatDecision {
    PlayCard {
        slot_index: usize,
        total_cards: usize,
        target_index: usize,
        spell_name: String,
        estimated_damage: f64,
        /// A landed hit has enough modeled damage without relying on a critical hit.
        is_lethal: bool,
    },
    Pass {
        reason: String,
    },
}

/// Concrete Turn-by-Turn Combat Evaluator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatTurnEvaluator {
    pub player_school: MagicSchool,
    pub gear_damage_multiplier: f64,
    pub critical_chance: f64,
    pub critical_damage_bonus: f64,
}

/// Piecewise StatRebalance resistance curve extracted from `CombatResolver::ProcessEquipmentEffectWards` (`0x1420efb20`).
/// Below the intersection threshold (default: 50% = 0.50), resistance scales linearly.
/// Above the threshold, an exponential soft cap curve with diminishing returns is applied.
pub fn stat_rebalance_resistance(raw_resist: f64, intersection_threshold: f64) -> f64 {
    if raw_resist <= 0.0 {
        return raw_resist; // Weakness / boost is unmitigated
    }
    let threshold = intersection_threshold.clamp(0.05, 0.95);
    if raw_resist <= threshold {
        raw_resist
    } else {
        let excess = raw_resist - threshold;
        let scale = 1.0 - threshold;
        #[cfg(feature = "std")]
        let diminished = scale * (1.0 - (-excess / scale).exp());
        #[cfg(not(feature = "std"))]
        let diminished = {
            let u = excess / scale;
            let exp_neg = 1.0 / (1.0 + u + (u * u) * 0.5);
            scale * (1.0 - exp_neg)
        };
        threshold + diminished
    }
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct DamageEstimate {
    pub expected: f64,
    pub without_crit: f64,
    pub with_crit: f64,
}

impl DamageEstimate {
    pub fn can_finish(&self, target: &CombatantState) -> bool {
        self.without_crit >= target.current_health
    }

    pub fn can_finish_with_crit(&self, target: &CombatantState) -> bool {
        self.with_crit >= target.current_health
    }
}

impl CombatTurnEvaluator {
    pub fn new(player_school: MagicSchool, gear_damage_multiplier: f64) -> Self {
        Self {
            player_school,
            gear_damage_multiplier: gear_damage_multiplier.max(0.0),
            critical_chance: 0.0,
            critical_damage_bonus: 0.0,
        }
    }

    /// Gear-derived critical hit chance (`0.0..=1.0`) and bonus damage percentage applied
    /// on a critical. `estimate_damage` folds these into an expected-value estimate
    /// (`raw_damage * (1 + chance * bonus)`); it never rolls or guarantees a crit. Absent
    /// a call to this, both default to zero and `estimate_damage` is unchanged from
    /// before critical hits were modeled.
    pub fn with_critical_hit(mut self, chance: f64, bonus: f64) -> Self {
        self.critical_chance = chance.clamp(0.0, 1.0);
        self.critical_damage_bonus = bonus.max(0.0);
        self
    }

    /// Estimates damage of a candidate spell against a target enemy.
    pub fn estimate_damage(
        &self,
        card: &CombatCardCandidate,
        player_blades: &[f64],
        target: &CombatantState,
    ) -> f64 {
        self.damage_estimate(card, player_blades, target).expected
    }

    fn damage_estimate(
        &self,
        card: &CombatCardCandidate,
        player_blades: &[f64],
        target: &CombatantState,
    ) -> DamageEstimate {
        if card.base_damage <= 0.0 {
            return DamageEstimate::default();
        }

        let mut multiplier = 1.0 + self.gear_damage_multiplier;

        // Apply player blades
        for blade in player_blades {
            multiplier *= 1.0 + blade;
        }

        // Apply enemy traps
        for trap in &target.traps {
            multiplier *= 1.0 + trap;
        }

        // Apply target resistance via authoritative StatRebalance curve
        let effective_resist = stat_rebalance_resistance(target.school_resistance, 0.50);
        let resist_factor = (1.0 - effective_resist).max(0.0);
        multiplier *= resist_factor;

        // Apply target wards (depleting absorption shields; see the module-level note).
        // Modeled the same way as traps/blades: each ward reduces the surviving fraction
        // of damage, so stacked wards compound rather than simply summing their percentages.
        for ward in &target.wards {
            multiplier *= (1.0 - ward).max(0.0);
        }

        let raw_damage = card.base_damage * multiplier;

        // Discrete critical hit calculation factoring in target critical block rating
        let effective_crit_chance =
            (self.critical_chance * (1.0 - target.critical_block_chance)).clamp(0.0, 1.0);
        let with_crit = raw_damage * (1.0 + self.critical_damage_bonus);
        let crit_adjusted_damage =
            raw_damage * (1.0 + effective_crit_chance * self.critical_damage_bonus);

        // Apply boss damage cap cheat if present
        let mut final_damage = crit_adjusted_damage;
        let mut without_crit = raw_damage;
        let mut with_crit_capped = with_crit;
        for cheat in &target.cheats {
            if let Some(CounterConstraint::CapDamagePerHit(cap)) = cheat.counter_constraint {
                if cap > 0.0 && final_damage > cap {
                    final_damage = cap;
                }
                if cap > 0.0 && without_crit > cap {
                    without_crit = cap;
                }
                if cap > 0.0 && with_crit_capped > cap {
                    with_crit_capped = cap;
                }
            }
        }

        DamageEstimate {
            expected: final_damage,
            without_crit,
            with_crit: with_crit_capped,
        }
    }

    /// Evaluates the turn with a fixed priority list and returns its first applicable decision (not a proven
    /// optimum). Among equally eligible cards, the required-DoT, blade, trap and standard-damage steps pick the
    /// highest magnitude (`base_damage` or `buff_percentage`); the low-health heal, multi-enemy AoE and lethal-check
    /// steps take the first match in hand order. `is_lethal` for a `DamageOverTime` card compares the whole DoT
    /// damage with current health, although DoT damage lands over later rounds.
    pub fn evaluate_turn(
        &self,
        pips: &CombatPips,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
    ) -> CombatDecision {
        self.evaluate_with_eligibility(hand, player, enemies, |card| {
            pips.can_afford(card, self.player_school)
        })
    }

    /// Ranks an already filtered hand when the observation supplies castability but not numeric costs.
    /// The caller must withhold cards whose castability or effects are unresolved.
    pub fn evaluate_observed_castable_hand(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
    ) -> CombatDecision {
        self.evaluate_with_eligibility(hand, player, enemies, |_| true)
    }

    fn evaluate_with_eligibility(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
        is_eligible: impl Fn(&CombatCardCandidate) -> bool,
    ) -> CombatDecision {
        let total_cards = hand.len();
        if total_cards == 0 {
            return CombatDecision::Pass {
                reason: String::from("Hand is empty"),
            };
        }

        let alive_enemies: Vec<&CombatantState> = enemies
            .iter()
            .filter(|e| e.is_alive && e.current_health > 0.0)
            .collect();

        if alive_enemies.is_empty() {
            return CombatDecision::Pass {
                reason: String::from("No living enemies remaining"),
            };
        }

        // Aggregate active counter-constraints from living enemies
        let mut forbid_traps = false;
        let mut forbid_blades = false;
        let mut forbid_healing = false;
        let mut require_dot = false;

        for enemy in &alive_enemies {
            for cheat in &enemy.cheats {
                match cheat.counter_constraint {
                    Some(CounterConstraint::ForbidTraps) => forbid_traps = true,
                    Some(CounterConstraint::ForbidBlades) => forbid_blades = true,
                    Some(CounterConstraint::ForbidHealing) => forbid_healing = true,
                    Some(CounterConstraint::RequireDamageOverTime) => require_dot = true,
                    _ => {}
                }
            }
        }

        // 1. Filter affordable cards
        let affordable: Vec<&CombatCardCandidate> =
            hand.iter().filter(|card| is_eligible(card)).collect();

        if affordable.is_empty() {
            return CombatDecision::Pass {
                reason: String::from("No affordable cards for available pips"),
            };
        }

        // 2. Health check: if critically low health (< 30%), prioritize HealSelf (unless forbidden)
        if player.health_ratio() < 0.30 && !forbid_healing {
            if let Some(heal) = affordable
                .iter()
                .find(|c| c.card_type == SpellCardType::HealSelf)
            {
                return CombatDecision::PlayCard {
                    slot_index: heal.slot_index,
                    total_cards,
                    target_index: player.pedestal_index, // Self (pedestal 4)
                    spell_name: heal.name.clone(),
                    estimated_damage: 0.0,
                    is_lethal: false,
                };
            }
        }

        // 3. DoT Requirement Priority: if boss requires DoT, prioritize affordable DamageOverTime spells
        if require_dot {
            let mut dot_spells: Vec<&CombatCardCandidate> = affordable
                .iter()
                .filter(|c| c.card_type == SpellCardType::DamageOverTime)
                .copied()
                .collect();
            if !dot_spells.is_empty() {
                dot_spells.sort_by(|a, b| {
                    b.base_damage
                        .partial_cmp(&a.base_damage)
                        .unwrap_or(core::cmp::Ordering::Equal)
                });
                let dot_card = dot_spells[0];
                let mut sorted_enemies = alive_enemies.clone();
                sorted_enemies.sort_by(|a, b| {
                    a.current_health
                        .partial_cmp(&b.current_health)
                        .unwrap_or(core::cmp::Ordering::Equal)
                });
                let target_enemy = sorted_enemies[0];
                let damage = self.damage_estimate(dot_card, &player.blades, target_enemy);
                return CombatDecision::PlayCard {
                    slot_index: dot_card.slot_index,
                    total_cards,
                    target_index: target_enemy.pedestal_index,
                    spell_name: dot_card.name.clone(),
                    estimated_damage: damage.expected,
                    is_lethal: damage.can_finish(target_enemy),
                };
            }
        }

        // 4. Multi-enemy AoE priority: in multi-enemy encounters (2+ alive), prioritize AoE damage spells
        // unless every enemy has a heavy ward (>= 50%) and the AoE is non-lethal (setup/ward-break first).
        if alive_enemies.len() >= 2 && !require_dot {
            if let Some(aoe) = affordable
                .iter()
                .find(|c| c.card_type == SpellCardType::DamageAoE)
            {
                let any_kill = alive_enemies
                    .iter()
                    .any(|e| self.damage_estimate(aoe, &player.blades, e).can_finish(e));
                let all_heavily_warded = alive_enemies
                    .iter()
                    .all(|e| e.wards.iter().any(|&w| w >= 0.50));
                if any_kill || !all_heavily_warded {
                    let first_est = self.estimate_damage(aoe, &player.blades, alive_enemies[0]);
                    return CombatDecision::PlayCard {
                        slot_index: aoe.slot_index,
                        total_cards,
                        target_index: 0, // AoE always targets pedestal 0
                        spell_name: aoe.name.clone(),
                        estimated_damage: first_est,
                        is_lethal: any_kill,
                    };
                }
            }
        }

        // 5. Finisher priority: does any affordable attack have enough non-critical damage?
        for card in &affordable {
            if card.card_type == SpellCardType::DamageSingle
                || card.card_type == SpellCardType::DamageOverTime
            {
                if require_dot && card.card_type != SpellCardType::DamageOverTime {
                    continue;
                }
                for enemy in &alive_enemies {
                    let damage = self.damage_estimate(card, &player.blades, enemy);
                    if damage.can_finish(enemy) {
                        return CombatDecision::PlayCard {
                            slot_index: card.slot_index,
                            total_cards,
                            target_index: enemy.pedestal_index,
                            spell_name: card.name.clone(),
                            estimated_damage: damage.expected,
                            is_lethal: true,
                        };
                    }
                }
            } else if card.card_type == SpellCardType::DamageAoE && !require_dot {
                // When 1 enemy alive, check if AoE kills it
                let enemy = alive_enemies[0];
                let damage = self.damage_estimate(card, &player.blades, enemy);
                if damage.can_finish(enemy) {
                    return CombatDecision::PlayCard {
                        slot_index: card.slot_index,
                        total_cards,
                        target_index: 0, // AoE always targets pedestal 0
                        spell_name: card.name.clone(),
                        estimated_damage: damage.expected,
                        is_lethal: true,
                    };
                }
            }
        }

        // 6. Buff stacking: if no lethal hit, but a Blade card is affordable and player has < 2 blades active
        if !forbid_blades && player.blades.len() < 2 {
            let mut blade_cards: Vec<&CombatCardCandidate> = affordable
                .iter()
                .filter(|c| c.card_type == SpellCardType::BladeSelf)
                .copied()
                .collect();
            if !blade_cards.is_empty() {
                blade_cards.sort_by(|a, b| {
                    b.buff_percentage
                        .partial_cmp(&a.buff_percentage)
                        .unwrap_or(core::cmp::Ordering::Equal)
                });
                let best_blade = blade_cards[0];
                return CombatDecision::PlayCard {
                    slot_index: best_blade.slot_index,
                    total_cards,
                    target_index: player.pedestal_index, // Self (pedestal 4)
                    spell_name: best_blade.name.clone(),
                    estimated_damage: 0.0,
                    is_lethal: false,
                };
            }
        }

        // 7. Trap stacking: if trap is affordable and target has no traps
        if !forbid_traps {
            let mut trap_cards: Vec<&CombatCardCandidate> = affordable
                .iter()
                .filter(|c| c.card_type == SpellCardType::TrapEnemy)
                .copied()
                .collect();
            if !trap_cards.is_empty() {
                trap_cards.sort_by(|a, b| {
                    b.buff_percentage
                        .partial_cmp(&a.buff_percentage)
                        .unwrap_or(core::cmp::Ordering::Equal)
                });
                let best_trap = trap_cards[0];
                if let Some(untrapped_enemy) = alive_enemies.iter().find(|e| e.traps.is_empty()) {
                    return CombatDecision::PlayCard {
                        slot_index: best_trap.slot_index,
                        total_cards,
                        target_index: untrapped_enemy.pedestal_index,
                        spell_name: best_trap.name.clone(),
                        estimated_damage: 0.0,
                        is_lethal: false,
                    };
                }
            }
        }

        // 8. Standard damage fallback: pick the highest damage card on the lowest-health enemy
        let mut damage_spells: Vec<&CombatCardCandidate> = affordable
            .iter()
            .filter(|c| {
                if require_dot {
                    c.card_type == SpellCardType::DamageOverTime
                } else {
                    c.card_type == SpellCardType::DamageSingle
                        || c.card_type == SpellCardType::DamageOverTime
                }
            })
            .copied()
            .collect();

        if !damage_spells.is_empty() {
            damage_spells.sort_by(|a, b| {
                b.base_damage
                    .partial_cmp(&a.base_damage)
                    .unwrap_or(core::cmp::Ordering::Equal)
            });
            let best_card = damage_spells[0];

            // Target lowest-health enemy
            let mut sorted_enemies = alive_enemies.clone();
            sorted_enemies.sort_by(|a, b| {
                a.current_health
                    .partial_cmp(&b.current_health)
                    .unwrap_or(core::cmp::Ordering::Equal)
            });
            let target_enemy = sorted_enemies[0];
            let has_heavy_ward = target_enemy.wards.iter().any(|&w| w >= 0.50);
            let chosen_card = if has_heavy_ward && best_card.pip_cost >= 3 {
                damage_spells
                    .iter()
                    .copied()
                    .find(|c| c.pip_cost == 0 && c.card_type == SpellCardType::DamageSingle)
                    .unwrap_or(best_card)
            } else {
                best_card
            };
            let damage = self.damage_estimate(chosen_card, &player.blades, target_enemy);

            return CombatDecision::PlayCard {
                slot_index: chosen_card.slot_index,
                total_cards,
                target_index: target_enemy.pedestal_index,
                spell_name: chosen_card.name.clone(),
                estimated_damage: damage.expected,
                is_lethal: damage.can_finish(target_enemy),
            };
        }

        // 9. If nothing productive can be done, pass to bank pips
        CombatDecision::Pass {
            reason: String::from("Passing to accumulate pips for high-value spell next round"),
        }
    }
}
