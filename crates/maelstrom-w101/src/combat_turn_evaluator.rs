//! `combat_turn_evaluator`: Turn-based card selection, pip arithmetic, and target arbitration.
//!
//! Evaluates candidate cards in hand against available regular/power pips, blade/trap
//! damage multipliers, and enemy health pools to determine the mathematically optimal
//! combat action within the 30-second decision window.
//!
//! Adheres strictly to `Facts â‰  Authority â‰  Actions`.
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
//! as `estimate_damage` inputs - wards on the target, critical hit on the evaluator
//! (gear-based, same as `gear_damage_multiplier`) - as an *expected-value* estimate, not
//! a guaranteed roll. No exact formula, percentage, or threshold was recovered from the
//! decompile; only that these are real, separate resolution steps. Treat the numbers a
//! caller supplies for wards/crit as its own estimate, the same way `gear_damage_multiplier`
//! already is.

use crate::combat_coach::profile::SchoolTotals;
use alloc::vec::Vec;
use alloc::{collections::BTreeMap, string::String};
use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry,
};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.combat.turn-evaluate",
        inputs: &["hand", "pips", "combatants"],
        outputs: &["combat-decision"],
        subscribes: &[DataTopic::Context, DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

/// Contract of `w101.combat.turn-evaluate`: choose this turn's action.
pub struct TurnEvaluate;

/// What one turn decision is made from.
pub struct TurnRequest<'a> {
    pub pips: &'a CombatPips,
    pub hand: &'a [CombatCardCandidate],
    pub player: &'a CombatantState,
    pub enemies: &'a [CombatantState],
}

impl Capability for TurnEvaluate {
    const ID: &'static str = "w101.combat.turn-evaluate";
    type Request<'a> = TurnRequest<'a>;
    type Response = CombatDecision;
}

impl CapabilityProvider<TurnEvaluate> for CombatTurnEvaluator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, turn: TurnRequest<'_>) -> CombatDecision {
        self.evaluate_turn(turn.pips, turn.hand, turn.player, turn.enemies)
    }
}

use maelstrom_core::recording_env::{
    MitigationExpiry, MultiWindowDispatchReceipt, MultiWindowDispatchRequest,
    MultiWindowEncounterArbiter, OrderedInterruptSpec, OutcomeDistribution, PartyVitalEntry,
    RecordingEnvError, ReplayDecisionScore, ReplayProviderMode, ScheduledWindowSlot,
    WindowSwitchReceipt,
};
use serde::{Deserialize, Serialize};

/// W101's combat policy, the pack file itself (`games/w101/combat_policy.json`): the one source
/// of the health floors below and of the flee and autopilot floors, also mounted as
/// `/policy/combat` and `/policy/autopilot` tags for the neutral `vitals_exit` and
/// `vitals_ready` rung programs.
pub const PACK_COMBAT_POLICY: &str = include_str!("../../../games/w101/combat_policy.json");

/// Health floors the turn evaluator uses to rank heals (pack `/combat_policy`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CombatHealthPolicy {
    /// At or under this health ratio a wizard is critical: heals outrank setup.
    pub emergency_health_ratio: f64,
    /// At or under this ratio, with incoming pressure at least
    /// [`Self::pressured_incoming_pressure`], heals also outrank setup.
    pub pressured_health_ratio: f64,
    /// The evaluator's incoming-threat estimate that counts as pressure.
    pub pressured_incoming_pressure: f64,
}

impl CombatHealthPolicy {
    /// The floors read from a policy file's `/combat_policy`.
    pub fn from_pack_policy(raw: &str) -> Result<Self, String> {
        let p = maelstrom_core::policy_tables::PackPolicy::parse(raw, "/combat_policy")?;
        Ok(Self {
            emergency_health_ratio: p.number("emergency_health_ratio")?,
            pressured_health_ratio: p.number("pressured_health_ratio")?,
            pressured_incoming_pressure: p.number("pressured_incoming_pressure")?,
        })
    }

    fn pressured(&self, ratio: f64, incoming_pressure: f64) -> bool {
        ratio <= self.pressured_health_ratio
            && incoming_pressure >= self.pressured_incoming_pressure
    }
}

impl Default for CombatHealthPolicy {
    /// The W101 pack's floors. If the embedded file ever fails to parse, every wizard below
    /// full health counts as critical, so heals are never passed over on a guessed floor.
    fn default() -> Self {
        Self::from_pack_policy(PACK_COMBAT_POLICY).unwrap_or(Self {
            emergency_health_ratio: 1.0,
            pressured_health_ratio: 1.0,
            pressured_incoming_pressure: 0.0,
        })
    }
}

/// Magic schools in Wizard101.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    ForbidAuras,
    RequireDamageOverTime,
    CapDamagePerHit(f64),
    ForbidHealing,
    ForbidAoE,
}

/// Declarative Boss Cheat Rule representing a scripted encounter mechanic.
///
/// Evaluated dynamically by `CombatTurnEvaluator` against `active_round`, `player_count`, and
/// enemy `health_ratio()` when those telemetry fields are supplied (falling back to conservatively
/// active when round/player-count are unspecified).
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
fn default_accuracy() -> f64 {
    1.0
}

/// Base budget across all scheduled ticks; independent from immediate impact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeriodicEffect {
    pub total: u32,
    pub rounds: u32,
}

impl PeriodicEffect {
    fn average_tick(&self) -> f64 {
        if self.rounds == 0 {
            0.0
        } else {
            f64::from(self.total) / f64::from(self.rounds)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatCardCandidate {
    pub slot_index: usize,
    pub name: String,
    pub school: MagicSchool,
    pub pip_cost: u32,
    pub shadow_pip_cost: u32,
    pub school_pip_cost: u32,
    /// The client supplied castability without a price. The cost fields are placeholders.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub pip_cost_unknown: bool,
    pub card_type: SpellCardType,
    pub base_damage: f64,
    pub buff_percentage: f64,
    pub heal_amount: f64,
    #[serde(default)]
    pub periodic_damage: Option<PeriodicEffect>,
    #[serde(default)]
    pub periodic_self_heal: Option<PeriodicEffect>,
    pub is_pet_will_cast: bool,
    pub spellement_tier: Option<SpellementTier>,
    #[serde(default)]
    pub pierce: f64,
    #[serde(default = "default_accuracy")]
    pub accuracy: f64,
    /// For School Prisms (e.g. *Fire Prism* -> `Some(MagicSchool::Ice)`).
    #[serde(default)]
    pub converts_to_school: Option<MagicSchool>,
    /// Lifesteal / Death Drain heal return fraction (e.g. `0.50` for *Scarecrow*, *Wraith*).
    #[serde(default)]
    pub drain_ratio: f64,
    /// Sun buff-enchantment (*Sharpened Blade*, *Potent Trap*) that pairs with `BladeSelf`/`TrapEnemy`.
    #[serde(default)]
    pub is_buff_enchant: bool,
    /// Personal 4-round aura (*Frenzy*, *Berserk*, *Fortify*).
    #[serde(default)]
    pub is_aura: bool,
    /// Global field bubble (*Wyldfire*, *Balefire*, *Sanctuary*).
    #[serde(default)]
    pub is_global: bool,
    /// Canonical stacking group key; identical keys on a target/caster do not stack.
    #[serde(default)]
    pub source_key: Option<String>,
}

impl CombatCardCandidate {
    fn is_plain_offensive_setup(&self) -> bool {
        matches!(
            self.card_type,
            SpellCardType::BladeSelf | SpellCardType::TrapEnemy
        ) && self.buff_percentage > 0.0
            && self.heal_amount == 0.0
            && self.base_damage == 0.0
            && self.periodic_damage.is_none()
            && self.periodic_self_heal.is_none()
            && self.converts_to_school.is_none()
            && !self.is_aura
            && !self.is_global
            && !self.is_buff_enchant
    }

    /// Project a flat Sun damage enchant across immediate and scheduled damage.
    /// The recorded Colossal Fire Dragon truncates each half of an odd bonus.
    pub fn with_flat_damage_enchant(&self, bonus: u32) -> Option<Self> {
        if bonus == 0
            || !matches!(
                self.card_type,
                SpellCardType::DamageSingle
                    | SpellCardType::DamageAoE
                    | SpellCardType::DamageOverTime
            )
        {
            return None;
        }
        let mut projected = self.clone();
        if let Some(dot) = projected.periodic_damage.as_mut() {
            let share = if self.base_damage > 0.0 {
                bonus / 2
            } else {
                bonus
            };
            dot.total = dot.total.checked_add(share)?;
            if self.base_damage > 0.0 {
                projected.base_damage += f64::from(share);
            }
        } else {
            projected.base_damage += f64::from(bonus);
        }
        Some(projected)
    }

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
            pip_cost_unknown: false,
            card_type,
            base_damage: 0.0,
            buff_percentage: 0.0,
            heal_amount: 0.0,
            periodic_damage: None,
            periodic_self_heal: None,
            is_pet_will_cast: false,
            spellement_tier: None,
            pierce: 0.0,
            accuracy: 1.0,
            converts_to_school: None,
            drain_ratio: 0.0,
            is_buff_enchant: false,
            is_aura: false,
            is_global: false,
            source_key: None,
        }
    }

    /// Construct a candidate for a hand whose eligibility is independently observed.
    pub fn from_unpriced_observation(
        slot_index: usize,
        name: impl Into<String>,
        school: MagicSchool,
        card_type: SpellCardType,
    ) -> Self {
        Self {
            pip_cost_unknown: true,
            ..Self::new(slot_index, name, school, 0, card_type)
        }
    }

    fn is_pip_free(&self) -> bool {
        !self.pip_cost_unknown
            && self.pip_cost == 0
            && self.shadow_pip_cost == 0
            && self.school_pip_cost == 0
    }

    pub fn with_prism(mut self, converts_to: MagicSchool) -> Self {
        self.converts_to_school = Some(converts_to);
        self
    }

    pub fn with_drain(mut self, drain_ratio: f64) -> Self {
        self.drain_ratio = drain_ratio.clamp(0.0, 2.0);
        self
    }

    pub fn as_buff_enchant(mut self, bonus_buff: f64) -> Self {
        self.is_buff_enchant = true;
        self.buff_percentage = bonus_buff.max(0.0);
        self
    }

    pub fn as_aura(mut self) -> Self {
        self.is_aura = true;
        self
    }

    pub fn as_global(mut self) -> Self {
        self.is_global = true;
        self
    }

    pub fn with_source_key(mut self, key: impl Into<String>) -> Self {
        self.source_key = Some(key.into());
        self
    }

    pub fn effective_source_key(&self) -> String {
        self.source_key
            .clone()
            .unwrap_or_else(|| crate::combat_knowledge_pack::canonical_source_key(&self.name, None))
    }

    pub fn with_pierce(mut self, pierce: f64) -> Self {
        self.pierce = pierce.clamp(0.0, 1.0);
        self
    }

    pub fn with_accuracy(mut self, accuracy: f64) -> Self {
        self.accuracy = accuracy.clamp(0.0, 1.0);
        self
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
        if card.pip_cost_unknown
            || card.shadow_pip_cost > self.shadow_pips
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

    // A definite conflict even if either spell receives the most favorable
    // pip assignment. Future pip grants and a particular spend order are unknown.
    fn costs_conflict(
        &self,
        setup: &CombatCardCandidate,
        heal: &CombatCardCandidate,
        wizard: MagicSchool,
    ) -> bool {
        if u64::from(setup.shadow_pip_cost) + u64::from(heal.shadow_pip_cost)
            > u64::from(self.shadow_pips)
        {
            return true;
        }
        let mut remaining = *self;
        for card in [setup, heal] {
            if card.school_pip_cost > u32::from(remaining.get_school_pips(card.school)) {
                return true;
            }
            if let Some(i) = card.school.school_pip_index() {
                remaining.school_pips[i] -= card.school_pip_cost as u8;
            }
        }
        let setup_capacity = remaining.effective_pips(setup.school, wizard);
        let heal_capacity = remaining.effective_pips(heal.school, wizard);
        let shared_capacity = if setup.school == heal.school {
            setup_capacity
        } else if setup.school == wizard || heal.school == wizard {
            remaining.effective_pips(wizard, wizard)
        } else {
            // Each off-school spell can double its own school pips only.
            setup_capacity.saturating_add(u32::from(remaining.get_school_pips(heal.school)))
        };
        setup.pip_cost > setup_capacity
            || heal.pip_cost > heal_capacity
            || u64::from(setup.pip_cost) + u64::from(heal.pip_cost) > u64::from(shared_capacity)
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
    /// Canonical source keys of blades currently active on this combatant (for non-stacking checks).
    #[serde(default)]
    pub active_blade_keys: Vec<String>,
    /// Canonical source keys of traps currently active on this combatant (for non-stacking checks).
    #[serde(default)]
    pub active_trap_keys: Vec<String>,
    /// Active school conversion prisms `(from_school, to_school)` placed on this combatant.
    #[serde(default)]
    pub active_prisms: Vec<(MagicSchool, MagicSchool)>,
    /// Innate per-school resist (`> 0.0`) or opposite-school boost (`< 0.0`) fractions.
    #[serde(default)]
    pub school_affinities: Vec<(MagicSchool, f64)>,
    /// Effective pips accumulated by this enemy (used for incoming burst threat prediction).
    #[serde(default)]
    pub enemy_effective_pips: u32,
    /// True if this combatant is stunned this round and cannot execute a card play.
    #[serde(default)]
    pub is_stunned: bool,
    /// Currently active personal 4-round aura name on this combatant, if any.
    #[serde(default)]
    pub active_aura: Option<String>,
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
            active_blade_keys: Vec::new(),
            active_trap_keys: Vec::new(),
            active_prisms: Vec::new(),
            school_affinities: Vec::new(),
            enemy_effective_pips: 0,
            is_stunned: false,
            active_aura: None,
        }
    }

    pub fn with_active_blade_keys(mut self, keys: Vec<String>) -> Self {
        self.active_blade_keys = keys;
        self
    }

    pub fn with_active_trap_keys(mut self, keys: Vec<String>) -> Self {
        self.active_trap_keys = keys;
        self
    }

    pub fn with_prism(mut self, from: MagicSchool, to: MagicSchool) -> Self {
        self.active_prisms.push((from, to));
        self
    }

    pub fn with_school_affinities(mut self, affinities: Vec<(MagicSchool, f64)>) -> Self {
        self.school_affinities = affinities;
        self
    }

    pub fn with_enemy_pips(mut self, effective_pips: u32) -> Self {
        self.enemy_effective_pips = effective_pips;
        self
    }

    pub fn as_stunned(mut self) -> Self {
        self.is_stunned = true;
        self
    }

    pub fn with_active_aura(mut self, aura_name: impl Into<String>) -> Self {
        self.active_aura = Some(aura_name.into());
        self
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

    /// Resolves incoming attack school after chaining any active prisms on this target.
    pub fn resolve_prism_school(&self, initial_school: MagicSchool) -> MagicSchool {
        let mut current = initial_school;
        for &(from, to) in &self.active_prisms {
            if current == from {
                current = to;
            }
        }
        current
    }

    /// Looks up innate school affinity resist (`> 0.0`) or boost (`< 0.0`) for `attack_school`.
    pub fn affinity_for(&self, attack_school: MagicSchool) -> f64 {
        self.school_affinities
            .iter()
            .find(|(s, _)| *s == attack_school)
            .map(|(_, r)| *r)
            .unwrap_or(0.0)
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

/// A single legal combat option scored by `CombatTurnEvaluator` using full turn context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredCombatOption {
    pub decision: CombatDecision,
    pub score: f64,
    #[serde(default)]
    pub survival_priority: SurvivalPriority,
    pub rationale: String,
    #[serde(default)]
    pub enchant_slot_index: Option<usize>,
    #[serde(default)]
    pub enchant_name: Option<String>,
}

/// Critical-health priorities precede the normal tactical score. Direct healing
/// counts usable immediate HP on resolution, excluding ticks and critical hits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SurvivalPriority {
    DeferredSetup,
    #[default]
    Ordinary,
    ImmediateHeal(u32),
    ImmediateVictory,
}

impl ScoredCombatOption {
    pub fn compare_rank(&self, other: &Self) -> core::cmp::Ordering {
        self.survival_priority
            .cmp(&other.survival_priority)
            .then_with(|| {
                self.score
                    .partial_cmp(&other.score)
                    .unwrap_or(core::cmp::Ordering::Equal)
            })
    }
}

/// Remaining-deck entry used to compute next-turn hypergeometric draw probabilities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckRemainingEntry {
    pub card_type: SpellCardType,
    pub copies: u32,
    #[serde(default)]
    pub base_damage: f64,
    #[serde(default)]
    pub pip_cost: u32,
}

/// Probability of drawing at least 1 copy of a target group (`target_copies` out of `deck_total`)
/// when drawing `draws` cards without replacement: `1 - C(N - M, k) / C(N, k)`.
pub fn hypergeometric_draw_prob(deck_total: u32, target_copies: u32, draws: u32) -> f64 {
    if deck_total == 0 || target_copies == 0 || draws == 0 {
        return 0.0;
    }
    let n = deck_total;
    let m = target_copies.min(n);
    let k = draws.min(n);
    if n - m < k {
        return 1.0;
    }
    let mut miss_prob = 1.0;
    for i in 0..k {
        miss_prob *= f64::from(n - m - i) / f64::from(n - i);
    }
    (1.0 - miss_prob).clamp(0.0, 1.0)
}

/// Multi-cue encounter context promoted from Beacon Watch escort qualification.
#[derive(Debug, Clone)]
pub struct EncounterTriageContext<'a> {
    pub ordered_interrupts: &'a [OrderedInterruptSpec],
    pub mitigation_expiries: &'a [MitigationExpiry],
    pub party_vitals: &'a [PartyVitalEntry],
    /// Optional validated N-turn outcome distributions keyed by `(slot_index, target_index)`.
    pub outcome_distributions: &'a BTreeMap<(usize, usize), OutcomeDistribution>,
}

/// Concrete Turn-by-Turn Combat Evaluator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatTurnEvaluator {
    pub player_school: MagicSchool,
    pub gear_damage_multiplier: f64,
    /// Verified upper bound on damage before this cast. Observed net losses
    /// and enemy pip counts do not establish a bound.
    #[serde(default)]
    pub max_damage_before_action: Option<u32>,
    pub critical_chance: f64,
    pub critical_damage_bonus: f64,
    #[serde(default)]
    pub pierce: f64,
    #[serde(default)]
    pub remaining_deck: Vec<DeckRemainingEntry>,
    /// Current 1-based combat round for dynamic `RoundNumber` cheat trigger evaluation.
    #[serde(default)]
    pub active_round: Option<u32>,
    /// Allied wizard count in the sigil for `PlayerCount` cheat trigger evaluation.
    #[serde(default)]
    pub player_count: Option<usize>,
    /// Seconds left in the 30s planning timer; `< 4.0s` suppresses slow 4-click enchant combos.
    #[serde(default)]
    pub planning_seconds_remaining: Option<f64>,
    /// Enables StatRebalance outgoing PvE gear damage diminishing returns above `1.50` (+150%).
    #[serde(default)]
    pub apply_pve_damage_soft_cap: bool,
    /// Active global field bubble name (e.g. `"Wyldfire"`, `"Sanctuary"`).
    #[serde(default)]
    pub active_global_name: Option<String>,
    /// Active global field damage bonus fraction applied to outgoing hits (e.g. `0.25` for *Wyldfire*).
    #[serde(default)]
    pub active_global_bonus: f64,
    // Installed only by the bound profile or explicit offline comparison adapter.
    #[serde(skip)]
    pub(crate) sheet_totals: BTreeMap<MagicSchool, SchoolTotals>,
    /// Health floors for heal ranking, from the pack.
    #[serde(default)]
    pub health_policy: CombatHealthPolicy,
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

/// Piecewise PvE outgoing gear damage bonus soft-cap curve (`intersection_threshold` default `1.50` = +150%).
pub fn stat_rebalance_damage_bonus(raw_bonus: f64, intersection_threshold: f64) -> f64 {
    if raw_bonus <= 0.0 {
        return raw_bonus;
    }
    let threshold = intersection_threshold.max(0.25);
    if raw_bonus <= threshold {
        raw_bonus
    } else {
        let excess = raw_bonus - threshold;
        let scale = 1.00;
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
            max_damage_before_action: None,
            critical_chance: 0.0,
            critical_damage_bonus: 0.0,
            pierce: 0.0,
            remaining_deck: Vec::new(),
            active_round: None,
            player_count: None,
            planning_seconds_remaining: None,
            apply_pve_damage_soft_cap: false,
            active_global_name: None,
            active_global_bonus: 0.0,
            sheet_totals: BTreeMap::new(),
            health_policy: CombatHealthPolicy::default(),
        }
    }

    pub fn with_round_context(mut self, round: u32, player_count: usize) -> Self {
        self.active_round = Some(round);
        self.player_count = Some(player_count);
        self
    }

    pub fn with_planning_timer(mut self, seconds_remaining: f64) -> Self {
        self.planning_seconds_remaining = Some(seconds_remaining);
        self
    }

    pub fn with_global_field(mut self, name: impl Into<String>, bonus: f64) -> Self {
        self.active_global_name = Some(name.into());
        self.active_global_bonus = bonus;
        self
    }

    pub fn with_pve_damage_soft_cap(mut self, enabled: bool) -> Self {
        self.apply_pve_damage_soft_cap = enabled;
        self
    }

    /// Evaluates whether a boss cheat rule is currently active given round, player count, and boss HP.
    pub fn is_cheat_active(&self, cheat: &BossCheatRule, enemy: &CombatantState) -> bool {
        match &cheat.trigger {
            CheatTriggerCondition::RoundNumber { modulo, offset } => {
                if *modulo <= 1 {
                    true
                } else if let Some(round) = self.active_round {
                    (round % modulo) == (offset % modulo)
                } else {
                    true
                }
            }
            CheatTriggerCondition::HealthThreshold { ratio } => enemy.health_ratio() <= *ratio,
            CheatTriggerCondition::PlayerCount { count } => {
                if let Some(pc) = self.player_count {
                    pc >= *count
                } else {
                    true
                }
            }
            CheatTriggerCondition::SpellCastType(_) | CheatTriggerCondition::LateJoiner => true,
        }
    }

    /// Supplies the remaining draw pile so `evaluate_all_options` can weight setup plays
    /// (blades/traps) by the hypergeometric probability of drawing follow-up hits.
    pub fn with_remaining_deck(mut self, remaining_deck: Vec<DeckRemainingEntry>) -> Self {
        self.remaining_deck = remaining_deck;
        self
    }

    /// Gear-derived armor/shield pierce fraction (`0.0..=1.0`).
    /// Reduces target wards first, and any remaining pierce reduces target `school_resistance`.
    pub fn with_pierce(mut self, pierce: f64) -> Self {
        self.pierce = pierce.clamp(0.0, 1.0);
        self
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

        let school = self.sheet_totals.get(&card.school);
        let raw_gear_damage = school
            .and_then(|row| row.damage_percent)
            .map_or(self.gear_damage_multiplier, |pct| f64::from(pct) / 100.0);
        let gear_damage = if self.apply_pve_damage_soft_cap {
            stat_rebalance_damage_bonus(raw_gear_damage, 1.50)
        } else {
            raw_gear_damage
        };
        let mut multiplier = 1.0 + gear_damage;

        if self.active_global_bonus != 0.0 {
            multiplier *= (1.0 + self.active_global_bonus).max(0.0);
        }

        // Apply player blades
        for blade in player_blades {
            multiplier *= 1.0 + blade;
        }

        // Apply enemy traps
        for trap in &target.traps {
            multiplier *= 1.0 + trap;
        }

        // Resolve effective school after any active Prisms on the target
        let effective_school = target.resolve_prism_school(card.school);

        // Apply target wards first (consuming gear + card pierce), then remaining pierce reduces resist.
        let gear_pierce = school
            .and_then(|row| row.armor_piercing_percent)
            .map_or(self.pierce, |pct| f64::from(pct) / 100.0);
        let mut remaining_pierce = (gear_pierce.max(0.0) + card.pierce.max(0.0)).clamp(0.0, 1.0);
        for &ward in &target.wards {
            let ward_val = ward.max(0.0);
            let effective_ward = (ward_val - remaining_pierce).max(0.0);
            remaining_pierce = (remaining_pierce - ward_val).max(0.0);
            multiplier *= (1.0 - effective_ward).max(0.0);
        }

        // Apply innate per-school affinity (resist > 0 mitigated by pierce; boost < 0 unmitigated)
        let affinity_resist = target.affinity_for(effective_school);
        if affinity_resist > 0.0 {
            let eff_affinity = (affinity_resist - remaining_pierce).max(0.0);
            remaining_pierce = (remaining_pierce - affinity_resist).max(0.0);
            multiplier *= (1.0 - eff_affinity).max(0.0);
        } else if affinity_resist < 0.0 {
            multiplier *= 1.0 - affinity_resist;
        }

        // Apply target flat/gear resistance via authoritative StatRebalance curve after leftover pierce
        let raw_resist = stat_rebalance_resistance(target.school_resistance, 0.50);
        let effective_resist = if raw_resist > 0.0 {
            (raw_resist - remaining_pierce).max(0.0)
        } else {
            raw_resist
        };
        let resist_factor = (1.0 - effective_resist).max(0.0);
        multiplier *= resist_factor;

        let raw_damage = card.base_damage * multiplier;

        // Discrete critical hit calculation factoring in target critical block rating
        let effective_crit_chance =
            (self.critical_chance * (1.0 - target.critical_block_chance)).clamp(0.0, 1.0);
        let with_crit = raw_damage * (1.0 + self.critical_damage_bonus);
        // A per-hit cap applies to each possible outcome before averaging (only when cheat trigger is active).
        let mut without_crit = raw_damage;
        let mut with_crit_capped = with_crit;
        for cheat in &target.cheats {
            if !self.is_cheat_active(cheat, target) {
                continue;
            }
            if let Some(CounterConstraint::CapDamagePerHit(cap)) = cheat.counter_constraint {
                if cap > 0.0 && without_crit > cap {
                    without_crit = cap;
                }
                if cap > 0.0 && with_crit_capped > cap {
                    with_crit_capped = cap;
                }
            }
        }

        DamageEstimate {
            expected: without_crit + effective_crit_chance * (with_crit_capped - without_crit),
            without_crit,
            with_crit: with_crit_capped,
        }
    }

    fn heal_option(
        card: &CombatCardCandidate,
        recipient: &CombatantState,
        total_cards: usize,
        incoming_threat_pressure: f64,
        label: &str,
    ) -> ScoredCombatOption {
        let health_ratio = recipient.health_ratio();
        let missing_hp = (recipient.max_health - recipient.current_health).max(0.0);
        let effective_heal = (card.heal_amount
            + card
                .periodic_self_heal
                .as_ref()
                .map_or(0.0, PeriodicEffect::average_tick))
        .min(missing_hp);
        let urgent_threshold = if incoming_threat_pressure >= 6.0 {
            0.45
        } else {
            0.30
        };
        let score = if health_ratio < urgent_threshold && card.heal_amount > 0.0 {
            50_000.0 + effective_heal
        } else if health_ratio < 0.65 {
            effective_heal * (1.0 - health_ratio) * 1.5 + incoming_threat_pressure * 25.0
        } else {
            // Paying for mostly overheal can consume every new pip indefinitely.
            let overheal = (card.heal_amount - effective_heal).max(0.0);
            let waste = if card.is_pip_free() { 0.0 } else { overheal };
            (effective_heal - waste) * 0.1
        };
        ScoredCombatOption {
            decision: CombatDecision::PlayCard {
                slot_index: card.slot_index,
                total_cards,
                target_index: recipient.pedestal_index,
                spell_name: card.name.clone(),
                estimated_damage: 0.0,
                is_lethal: false,
            },
            score,
            rationale: format!(
                "{label}: hp_ratio={health_ratio:.2}, effective_heal={effective_heal:.0}"
            ),
            survival_priority: SurvivalPriority::Ordinary,
            enchant_slot_index: None,
            enchant_name: None,
        }
    }

    /// Evaluates every legal `(card, target)` option and `Pass`, returning them ranked highest-score first.
    pub fn evaluate_all_options(
        &self,
        pips: &CombatPips,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
    ) -> Vec<ScoredCombatOption> {
        self.evaluate_all_options_with_eligibility(hand, player, enemies, Some(pips), None)
    }

    /// Evaluates every legal option for an already filtered castable hand, ranked highest-score first.
    pub fn evaluate_observed_options(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
    ) -> Vec<ScoredCombatOption> {
        self.evaluate_all_options_with_eligibility(hand, player, enemies, None, None)
    }

    /// Rank a confirmed ally heal against passing, or against ordinary offensive
    /// setup when the recipient is critically hurt or under high pip pressure.
    pub(crate) fn evaluate_party_recovery(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
        allies: &[CombatantState],
        friendly_slots: &[usize],
    ) -> Vec<ScoredCombatOption> {
        self.evaluate_all_options_with_eligibility(
            hand,
            player,
            enemies,
            None,
            Some((allies, friendly_slots)),
        )
    }

    /// Evaluates legal `(card, target)` options using the typed multi-cue encounter contracts
    /// promoted from Beacon Watch qualification (`OrderedInterruptSpec`, `MitigationExpiry`,
    /// `PartyVitalEntry`, and `OutcomeDistribution`).
    ///
    /// Fails closed on any invalid `OutcomeDistribution` simplex (`RecordingEnvError`).
    ///
    /// Ranking rules:
    /// 1. Ordered lethal AoE/sweep interrupts attach `CounterConstraint::ForbidAoE` so `DamageAoE`
    ///    is vetoed before scoring.
    /// 2. Expiring player mitigation wards (`remaining_turns <= 1`) boost `ShieldSelf` defensive
    ///    urgency.
    /// 3. Critical non-self party vitals (`hp_ratio <= 0.30` or `incoming_pressure >= 0.50`)
    ///    promote targeted ally heals (`HealAlly`) ahead of ordinary non-lethal offense.
    /// 4. When validated `OutcomeDistribution` forecasts are supplied for options, primary rank is
    ///    `win_prob - loss_prob`, breaking ties with the evaluator's card ranking.
    pub fn evaluate_encounter_options(
        &self,
        pips: Option<&CombatPips>,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
        allies: &[CombatantState],
        friendly_slots: &[usize],
        ctx: &EncounterTriageContext<'_>,
    ) -> Result<Vec<ScoredCombatOption>, RecordingEnvError> {
        for dist in ctx.outcome_distributions.values() {
            dist.validate()?;
        }

        // 1. Ordered interrupts: respect order_index; any lethal AoE/sweep interrupt vetoes AoE.
        let mut sorted_interrupts: Vec<&OrderedInterruptSpec> =
            ctx.ordered_interrupts.iter().collect();
        sorted_interrupts.sort_by_key(|i| i.order_index);
        let lethal_aoe_interrupt = sorted_interrupts.iter().any(|intr| {
            if !intr.lethal_if_triggered {
                return false;
            }
            let trig = intr.trigger_kind.to_ascii_lowercase();
            trig.contains("sweep") || trig.contains("aoe")
        });

        let mut patched_enemies: Vec<CombatantState> = enemies.to_vec();
        if lethal_aoe_interrupt {
            if let Some(first_alive) = patched_enemies
                .iter_mut()
                .find(|e| e.is_alive && e.current_health > 0.0)
            {
                first_alive.cheats.push(BossCheatRule {
                    name: String::from("OrderedInterrupt::ForbidAoE"),
                    trigger: CheatTriggerCondition::SpellCastType(SpellCardType::DamageAoE),
                    phase: CheatInterruptPhase::ImmediateReaction,
                    effect: CheatEffect::InterruptStun,
                    counter_constraint: Some(CounterConstraint::ForbidAoE),
                });
            }
        }

        // 2. Sync ally vitals from PartyVitalEntry where actor_id matches ally.name.
        let mut patched_allies: Vec<CombatantState> = allies.to_vec();
        let mut urgent_ally_pedestals: Vec<usize> = Vec::new();
        for vital in ctx.party_vitals {
            if vital.is_self || vital.provenance.missing {
                continue;
            }
            // Policy thresholds, not measured game facts: chosen for the Beacon Watch escort test
            // scenarios; unvalidated against W101 combat.
            let is_urgent = vital.hp_ratio() <= 0.30 || vital.incoming_pressure >= 0.50;
            for ally in &mut patched_allies {
                if ally.name == vital.actor_id {
                    if vital.max_hp > 0 {
                        ally.max_health = vital.max_hp as f64;
                        ally.current_health = vital.hp as f64;
                    }
                    if is_urgent {
                        urgent_ally_pedestals.push(ally.pedestal_index);
                    }
                }
            }
        }

        let party_arg = (!patched_allies.is_empty() && !friendly_slots.is_empty())
            .then_some((patched_allies.as_slice(), friendly_slots));
        let mut options = self.evaluate_all_options_with_eligibility(
            hand,
            player,
            &patched_enemies,
            pips,
            party_arg,
        );

        // 3. Mitigation expiry urgency: boost ShieldSelf when a player ward expires within 1 turn.
        //    This only raises shield options already generated above; a healthy player (hp >= 85%,
        //    threat < 6) gets no ShieldSelf option, so an expiring ward does not surface one.
        let ward_expiring = ctx.mitigation_expiries.iter().any(|m| {
            !m.provenance.missing
                && m.remaining_turns <= 1
                && (m.subject_id == player.name
                    || m.subject_id == "wizard-self"
                    || m.subject_id == "self")
        });
        if ward_expiring {
            for opt in &mut options {
                if let CombatDecision::PlayCard { slot_index, .. } = opt.decision {
                    if hand.iter().any(|c| {
                        c.slot_index == slot_index && c.card_type == SpellCardType::ShieldSelf
                    }) {
                        opt.score += 2_500.0;
                        opt.rationale.push_str("; player ward expiring (<=1 turn)");
                    }
                }
            }
        }

        // 4. Urgent escort/ally healing triage: synthesize and elevate targeted HealAlly candidates
        //    when an ally is critically wounded or under high incoming pressure (respecting ForbidHealing).
        let healing_forbidden = patched_enemies.iter().any(|e| {
            e.is_alive
                && e.current_health > 0.0
                && e.cheats.iter().any(|c| {
                    self.is_cheat_active(c, e)
                        && c.counter_constraint == Some(CounterConstraint::ForbidHealing)
                })
        });
        if !urgent_ally_pedestals.is_empty() && !healing_forbidden {
            for card in hand {
                if card.card_type != SpellCardType::HealSelf
                    || card.heal_amount <= 0.0
                    || card.accuracy <= 0.0
                    || !friendly_slots.contains(&card.slot_index)
                    || !pips.is_none_or(|pool| pool.can_afford(card, self.player_school))
                {
                    continue;
                }
                for ally in patched_allies.iter().filter(|a| {
                    a.is_alive
                        && a.current_health > 0.0
                        && a.current_health < a.max_health
                        && urgent_ally_pedestals.contains(&a.pedestal_index)
                }) {
                    let gain =
                        (card.heal_amount.min(ally.max_health - ally.current_health) as u32).max(1);
                    let already_present = options.iter_mut().find(|o| {
                        matches!(
                            o.decision,
                            CombatDecision::PlayCard {
                                slot_index,
                                target_index,
                                ..
                            } if slot_index == card.slot_index && target_index == ally.pedestal_index
                        )
                    });
                    if let Some(existing) = already_present {
                        existing.survival_priority = SurvivalPriority::ImmediateHeal(gain);
                        existing.score += 12_000.0;
                        existing
                            .rationale
                            .push_str("; urgent escort/ally vital triage");
                    } else {
                        let mut opt = Self::heal_option(card, ally, hand.len(), 6.0, "HealAlly");
                        opt.survival_priority = SurvivalPriority::ImmediateHeal(gain);
                        opt.score += 12_000.0;
                        opt.rationale.push_str("; urgent escort/ally vital triage");
                        options.push(opt);
                    }
                }
            }
        }

        // 5. Rank by validated OutcomeDistribution net victory margin (win_prob - loss_prob),
        //    breaking ties by the evaluator's own ranking (`rank_options`).
        if !ctx.outcome_distributions.is_empty() {
            let lookup_margin = |opt: &ScoredCombatOption| -> Option<f64> {
                match opt.decision {
                    CombatDecision::PlayCard {
                        slot_index,
                        target_index,
                        ..
                    } => ctx
                        .outcome_distributions
                        .get(&(slot_index, target_index))
                        .map(OutcomeDistribution::net_victory_margin),
                    CombatDecision::Pass { .. } => None,
                }
            };
            // Survival tier first: a forecast covering only some options must not lift, say, a
            // negative-margin strike above an unforecast urgent ally heal.
            let tier = |o: &ScoredCombatOption| match o.survival_priority {
                SurvivalPriority::ImmediateVictory => 3u8,
                SurvivalPriority::ImmediateHeal(_) => 2,
                SurvivalPriority::Ordinary => 1,
                SurvivalPriority::DeferredSetup => 0,
            };
            options.sort_by(|a, b| {
                tier(b)
                    .cmp(&tier(a))
                    .then_with(|| match (lookup_margin(a), lookup_margin(b)) {
                        (Some(ma), Some(mb)) => mb.total_cmp(&ma).then_with(|| b.compare_rank(a)),
                        (Some(_), None) => core::cmp::Ordering::Less,
                        (None, Some(_)) => core::cmp::Ordering::Greater,
                        (None, None) => b.compare_rank(a),
                    })
            });
        } else {
            options.sort_by(|a, b| b.compare_rank(a));
        }

        Ok(options)
    }

    /// Executes one multi-window recorded combat turn through [`MultiWindowEncounterArbiter`]
    /// and [`Self::evaluate_encounter_options`] without ever dispatching physical OS input.
    ///
    /// # Safety & Fail-Closed Invariants
    /// 1. Concurrently observes all registered windows via [`MultiWindowEncounterArbiter::observe_all_windows`].
    /// 2. Queries earliest-deadline-first scheduling via [`MultiWindowEncounterArbiter::next_urgent_window`];
    ///    expired undispatched deadlines fail closed.
    /// 3. Evaluates legal card/target options using the scheduled window's observed interrupts,
    ///    mitigation expiries, and party vitals; fails closed if no ranked option maps to a legal
    ///    candidate in `obs.legal_action_candidates`.
    /// 4. Explicitly switches virtual focus when required (`physical_window_activated = false`)
    ///    and lands an exactly-once virtual dispatch (`physical_input_dispatched = false`), leaving
    ///    all passive windows strictly untouched.
    pub fn execute_next_arbiter_combat_turn(
        &self,
        arbiter: &mut MultiWindowEncounterArbiter,
        window_inputs: &BTreeMap<String, WindowCombatTurnInput<'_>>,
        now_ms: u64,
        mode: ReplayProviderMode,
    ) -> Result<Option<MultiWindowCombatStepReceipt>, RecordingEnvError> {
        let all_obs = arbiter.observe_all_windows(now_ms, mode)?;
        let observed_window_count = all_obs.len();
        let Some(selected_slot) = arbiter.next_urgent_window(now_ms, mode)? else {
            return Ok(None);
        };

        let Some(obs) = all_obs.get(&selected_slot.window_id) else {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: selected_slot.window_id,
            });
        };
        let Some(input) = window_inputs.get(&selected_slot.window_id) else {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: selected_slot.window_id,
            });
        };

        let ctx = EncounterTriageContext {
            ordered_interrupts: &obs.ordered_interrupts,
            mitigation_expiries: &obs.mitigation_expiries,
            party_vitals: &obs.party_vitals,
            outcome_distributions: &input.outcome_distributions,
        };
        let ranked = self.evaluate_encounter_options(
            input.pips,
            input.hand,
            input.player,
            input.enemies,
            input.allies,
            input.friendly_slots,
            &ctx,
        )?;

        // Pick the highest-ranked PlayCard option whose (slot, target) maps to a legal candidate
        // in the freshly observed window. Fail closed if nothing legal is mapped.
        let mut selected: Option<(
            ScoredCombatOption,
            String,
            Option<String>,
            Option<OutcomeDistribution>,
        )> = None;
        for opt in ranked {
            // A Pass ranked above every mapped card is the evaluator's decision for this turn
            // (stunned, saving pips); playing the next card down would override it. Stop and
            // dispatch nothing.
            if matches!(opt.decision, CombatDecision::Pass { .. }) {
                return Err(RecordingEnvError::IllegalAction {
                    action_id: String::from("evaluator-chose-pass"),
                });
            }
            if let CombatDecision::PlayCard {
                slot_index,
                target_index,
                ..
            } = opt.decision
            {
                if let Some((action_id, target_actor_id)) =
                    input.action_binding.get(&(slot_index, target_index))
                {
                    let is_legal = obs.legal_action_candidates.iter().any(|c| {
                        c.legal
                            && c.action_id == *action_id
                            && c.target_actor_id == *target_actor_id
                    });
                    if is_legal {
                        let forecast = input
                            .outcome_distributions
                            .get(&(slot_index, target_index))
                            .cloned();
                        selected =
                            Some((opt, action_id.clone(), target_actor_id.clone(), forecast));
                        break;
                    }
                }
            }
        }
        let Some((chosen_option, action_id, target_actor_id, forecast)) = selected else {
            return Err(RecordingEnvError::IllegalAction {
                action_id: String::from("no-mapped-legal-action"),
            });
        };

        let switch_receipt = if selected_slot.requires_window_switch
            || arbiter.active_window_id() != Some(selected_slot.window_id.as_str())
        {
            Some(arbiter.switch_active_window(&selected_slot.window_id, now_ms, mode)?)
        } else {
            None
        };

        let dispatch_req = MultiWindowDispatchRequest {
            target_window_id: selected_slot.window_id.clone(),
            expected_encounter_id: obs.binding.encounter_id.clone(),
            expected_revision: obs.binding.revision,
            decision_time_ms: now_ms,
            mode,
            action_id,
            target_actor_id,
        };
        let dispatch_receipt = arbiter.dispatch_to_window(&dispatch_req)?;
        let score = arbiter.score_dispatch(&dispatch_receipt, forecast)?;

        Ok(Some(MultiWindowCombatStepReceipt {
            selected_slot,
            switch_receipt,
            chosen_option,
            dispatch_receipt,
            score,
            observed_window_count,
        }))
    }
}

/// Per-window combat snapshot tying a registered [`MultiWindowEncounterArbiter`] window to its
/// W101 combatant state, legal card hand, and explicit `(slot_index, target_pedestal)` action mapping.
#[derive(Debug, Clone)]
pub struct WindowCombatTurnInput<'a> {
    pub pips: Option<&'a CombatPips>,
    pub hand: &'a [CombatCardCandidate],
    pub player: &'a CombatantState,
    pub enemies: &'a [CombatantState],
    pub allies: &'a [CombatantState],
    pub friendly_slots: &'a [usize],
    /// Maps `(slot_index, target_pedestal)` to `(action_id, target_actor_id)` present in the
    /// observed window's `legal_action_candidates`.
    pub action_binding: BTreeMap<(usize, usize), (String, Option<String>)>,
    /// Optional validated `OutcomeDistribution` forecasts keyed by `(slot_index, target_pedestal)`.
    pub outcome_distributions: BTreeMap<(usize, usize), OutcomeDistribution>,
}

/// Auditable result of one multi-window combat turn routed through
/// [`MultiWindowEncounterArbiter`] and [`CombatTurnEvaluator::evaluate_encounter_options`].
#[derive(Debug, Clone, PartialEq)]
pub struct MultiWindowCombatStepReceipt {
    pub selected_slot: ScheduledWindowSlot,
    pub switch_receipt: Option<WindowSwitchReceipt>,
    pub chosen_option: ScoredCombatOption,
    pub dispatch_receipt: MultiWindowDispatchReceipt,
    pub score: ReplayDecisionScore,
    pub observed_window_count: usize,
}

impl CombatTurnEvaluator {
    /// Evaluates every legal option in the turn using full combat context and returns the top-ranked decision.
    pub fn evaluate_turn(
        &self,
        pips: &CombatPips,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
    ) -> CombatDecision {
        self.evaluate_with_eligibility(hand, player, enemies, Some(pips))
    }

    /// Ranks an already filtered hand when the observation supplies castability but not numeric costs.
    /// The caller must withhold cards whose castability or effects are unresolved.
    pub fn evaluate_observed_castable_hand(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
    ) -> CombatDecision {
        self.evaluate_with_eligibility(hand, player, enemies, None)
    }

    fn evaluate_with_eligibility(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
        pips: Option<&CombatPips>,
    ) -> CombatDecision {
        self.evaluate_all_options_with_eligibility(hand, player, enemies, pips, None)
            .into_iter()
            .next()
            .map(|opt| opt.decision)
            .unwrap_or_else(|| CombatDecision::Pass {
                reason: String::from("No legal options available"),
            })
    }

    fn evaluate_all_options_with_eligibility(
        &self,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
        pips: Option<&CombatPips>,
        party: Option<(&[CombatantState], &[usize])>,
    ) -> Vec<ScoredCombatOption> {
        let is_eligible = |card: &CombatCardCandidate| {
            pips.is_none_or(|pool| pool.can_afford(card, self.player_school))
        };
        if player.is_stunned {
            return vec![ScoredCombatOption {
                decision: CombatDecision::Pass {
                    reason: String::from("Player is stunned this round"),
                },
                score: 1.0,
                rationale: String::from("Player stunned -> forced Pass"),
                survival_priority: SurvivalPriority::Ordinary,
                enchant_slot_index: None,
                enchant_name: None,
            }];
        }

        let total_cards = hand.len();
        if total_cards == 0 {
            return vec![ScoredCombatOption {
                decision: CombatDecision::Pass {
                    reason: String::from("Hand is empty"),
                },
                score: 1.0,
                rationale: String::from("Hand is empty"),
                survival_priority: SurvivalPriority::Ordinary,
                enchant_slot_index: None,
                enchant_name: None,
            }];
        }

        let alive_enemies: Vec<&CombatantState> = enemies
            .iter()
            .filter(|e| e.is_alive && e.current_health > 0.0)
            .collect();

        if alive_enemies.is_empty() {
            return vec![ScoredCombatOption {
                decision: CombatDecision::Pass {
                    reason: String::from("No living enemies remaining"),
                },
                score: 1.0,
                rationale: String::from("No living enemies remaining"),
                survival_priority: SurvivalPriority::Ordinary,
                enchant_slot_index: None,
                enchant_name: None,
            }];
        }

        let mut forbid_traps = false;
        let mut forbid_blades = false;
        let mut forbid_auras = false;
        let mut forbid_healing = false;
        let mut forbid_aoe = false;
        let mut require_dot = false;

        for enemy in &alive_enemies {
            for cheat in &enemy.cheats {
                if !self.is_cheat_active(cheat, enemy) {
                    continue;
                }
                if cheat.phase == CheatInterruptPhase::ImmediateReaction
                    && cheat.trigger
                        == CheatTriggerCondition::SpellCastType(SpellCardType::DamageAoE)
                {
                    forbid_aoe = true;
                }
                match cheat.counter_constraint {
                    Some(CounterConstraint::ForbidTraps) => forbid_traps = true,
                    Some(CounterConstraint::ForbidBlades) => forbid_blades = true,
                    Some(CounterConstraint::ForbidAuras) => forbid_auras = true,
                    Some(CounterConstraint::ForbidHealing) => forbid_healing = true,
                    Some(CounterConstraint::ForbidAoE) => forbid_aoe = true,
                    Some(CounterConstraint::RequireDamageOverTime) => require_dot = true,
                    _ => {}
                }
            }
        }

        let affordable: Vec<&CombatCardCandidate> = hand
            .iter()
            .filter(|c| {
                is_eligible(c)
                    && !(forbid_healing && (c.heal_amount > 0.0 || c.periodic_self_heal.is_some()))
            })
            .collect();
        if affordable.is_empty() {
            return vec![ScoredCombatOption {
                decision: CombatDecision::Pass {
                    reason: String::from("No affordable cards for available pips"),
                },
                score: 1.0,
                rationale: String::from("No affordable cards for available pips"),
                survival_priority: SurvivalPriority::Ordinary,
                enchant_slot_index: None,
                enchant_name: None,
            }];
        }

        let mut options: Vec<ScoredCombatOption> = Vec::new();
        let health_ratio = player.health_ratio();
        let missing_hp = (player.max_health - player.current_health).max(0.0);

        // Incoming enemy burst threat: enemy pips amplified by active enemy blades
        let incoming_threat_pressure: f64 = alive_enemies
            .iter()
            .filter(|enemy| !enemy.is_stunned)
            .map(|e| {
                let blade_amp = 1.0 + e.blades.iter().copied().filter(|b| *b > 0.0).sum::<f64>();
                (e.enemy_effective_pips as f64) * blade_amp
            })
            .sum();

        let has_hand_attack = hand.iter().any(|c| {
            matches!(
                c.card_type,
                SpellCardType::DamageSingle
                    | SpellCardType::DamageAoE
                    | SpellCardType::DamageOverTime
            )
        });
        let follow_up_factor = if has_hand_attack || self.remaining_deck.is_empty() {
            1.0
        } else {
            let total_rem: u32 = self.remaining_deck.iter().map(|e| e.copies).sum();
            let attack_rem: u32 = self
                .remaining_deck
                .iter()
                .filter(|e| {
                    matches!(
                        e.card_type,
                        SpellCardType::DamageSingle
                            | SpellCardType::DamageAoE
                            | SpellCardType::DamageOverTime
                    )
                })
                .map(|e| e.copies)
                .sum();
            let draws = (7usize.saturating_sub(total_cards.saturating_sub(1))).max(1) as u32;
            0.5 + 0.5 * hypergeometric_draw_prob(total_rem, attack_rem, draws)
        };

        for card in &affordable {
            match card.card_type {
                SpellCardType::HealSelf => {
                    if forbid_healing {
                        continue;
                    }
                    options.push(Self::heal_option(
                        card,
                        player,
                        total_cards,
                        incoming_threat_pressure,
                        "HealSelf",
                    ));
                }
                SpellCardType::ShieldSelf => {
                    if card.is_aura
                        && player
                            .active_aura
                            .as_ref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(&card.name))
                    {
                        options.push(ScoredCombatOption {
                            decision: CombatDecision::PlayCard {
                                slot_index: card.slot_index,
                                total_cards,
                                target_index: player.pedestal_index,
                                spell_name: card.name.clone(),
                                estimated_damage: 0.0,
                                is_lethal: false,
                            },
                            score: 0.5,
                            rationale: format!("Defensive aura {} already active", card.name),
                            survival_priority: SurvivalPriority::Ordinary,
                            enchant_slot_index: None,
                            enchant_name: None,
                        });
                        continue;
                    }
                    if health_ratio >= 0.85 && incoming_threat_pressure < 6.0 {
                        continue;
                    }
                    let shield_mag = card.buff_percentage.abs().max(0.25);
                    let base_threat =
                        (alive_enemies.len() as f64).min(4.0) * (1.0 - health_ratio).max(0.15);
                    let pip_burst_bonus = if incoming_threat_pressure >= 6.0 {
                        incoming_threat_pressure * 380.0 * shield_mag
                    } else {
                        incoming_threat_pressure * 40.0 * shield_mag
                    };
                    let score = 220.0 * shield_mag * base_threat + pip_burst_bonus;
                    options.push(ScoredCombatOption {
                        decision: CombatDecision::PlayCard {
                            slot_index: card.slot_index,
                            total_cards,
                            target_index: player.pedestal_index,
                            spell_name: card.name.clone(),
                            estimated_damage: 0.0,
                            is_lethal: false,
                        },
                        score,
                        rationale: format!(
                            "ShieldSelf: hp_ratio={health_ratio:.2}, enemies={}, threat={incoming_threat_pressure:.1}",
                            alive_enemies.len()
                        ),
                        survival_priority: SurvivalPriority::Ordinary,
                        enchant_slot_index: None,
                        enchant_name: None,
                    });
                }
                SpellCardType::BladeSelf => {
                    if (forbid_auras && card.is_aura)
                        || (forbid_blades && !card.is_aura && !card.is_global)
                    {
                        continue;
                    }
                    let card_key = card.effective_source_key();
                    let is_duplicate_blade = !card.is_aura
                        && !card.is_global
                        && player
                            .active_blade_keys
                            .iter()
                            .any(|k| k.eq_ignore_ascii_case(&card_key));
                    let is_duplicate_aura = card.is_aura
                        && player
                            .active_aura
                            .as_ref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(&card.name));
                    let is_duplicate_global = card.is_global
                        && self
                            .active_global_name
                            .as_ref()
                            .is_some_and(|g| g.eq_ignore_ascii_case(&card.name));

                    let (score, rationale) = if is_duplicate_blade
                        || is_duplicate_aura
                        || is_duplicate_global
                    {
                        (
                            0.5,
                            format!("Non-stacking buff '{}' is already active", card.name),
                        )
                    } else if card.is_aura {
                        let s = (1_600.0 + card.buff_percentage * 1_000.0
                            - (card.pip_cost as f64) * 10.0)
                            * follow_up_factor;
                        (
                            s,
                            format!(
                                "AuraSelf {}: buff={:.0}%, follow_up={follow_up_factor:.2}",
                                card.name,
                                card.buff_percentage * 100.0
                            ),
                        )
                    } else if card.is_global {
                        let s = (1_450.0 + card.buff_percentage * 900.0
                            - (card.pip_cost as f64) * 10.0)
                            * follow_up_factor;
                        (
                            s,
                            format!(
                                "GlobalField {}: buff={:.0}%, follow_up={follow_up_factor:.2}",
                                card.name,
                                card.buff_percentage * 100.0
                            ),
                        )
                    } else {
                        let raw_score = if player.blades.len() < 2 {
                            1_500.0 + card.buff_percentage * 1_000.0 - (card.pip_cost as f64) * 10.0
                        } else if player.blades.len() == 2 {
                            350.0 + card.buff_percentage * 500.0
                        } else {
                            50.0 + card.buff_percentage * 100.0
                        };
                        (
                                raw_score * follow_up_factor,
                                format!(
                                    "BladeSelf: existing_blades={}, buff={:.0}%, follow_up={follow_up_factor:.2}",
                                    player.blades.len(),
                                    card.buff_percentage * 100.0
                                ),
                            )
                    };

                    options.push(ScoredCombatOption {
                        decision: CombatDecision::PlayCard {
                            slot_index: card.slot_index,
                            total_cards,
                            target_index: player.pedestal_index,
                            spell_name: card.name.clone(),
                            estimated_damage: 0.0,
                            is_lethal: false,
                        },
                        score,
                        rationale,
                        survival_priority: SurvivalPriority::Ordinary,
                        enchant_slot_index: None,
                        enchant_name: None,
                    });
                }
                SpellCardType::TrapEnemy => {
                    if forbid_traps {
                        continue;
                    }
                    let card_key = card.effective_source_key();
                    for enemy in &alive_enemies {
                        // School Prism evaluation (converts_to_school == Some(to_school))
                        if let Some(to_school) = card.converts_to_school {
                            let from_school = card.school;
                            let already_prismed =
                                enemy.active_prisms.contains(&(from_school, to_school));
                            let current_resist = enemy.affinity_for(from_school).max(
                                if enemy.school == from_school {
                                    enemy.school_resistance
                                } else {
                                    0.0
                                },
                            );
                            let (score, rationale) = if already_prismed {
                                (
                                    0.5,
                                    format!(
                                        "Prism {} already active on {} (avoiding double-flip)",
                                        card.name, enemy.name
                                    ),
                                )
                            } else if current_resist >= 0.25 {
                                (
                                    2_400.0 + current_resist * 600.0
                                        - (card.pip_cost as f64) * 10.0,
                                    format!(
                                        "Prism {} on {}: converts {:?}->{:?} bypassing {:.0}% resist",
                                        card.name,
                                        enemy.name,
                                        from_school,
                                        to_school,
                                        current_resist * 100.0
                                    ),
                                )
                            } else {
                                (
                                    15.0,
                                    format!(
                                        "Prism {} unnecessary on {} (resist={:.0}%)",
                                        card.name,
                                        enemy.name,
                                        current_resist * 100.0
                                    ),
                                )
                            };
                            options.push(ScoredCombatOption {
                                decision: CombatDecision::PlayCard {
                                    slot_index: card.slot_index,
                                    total_cards,
                                    target_index: enemy.pedestal_index,
                                    spell_name: card.name.clone(),
                                    estimated_damage: 0.0,
                                    is_lethal: false,
                                },
                                score,
                                rationale,
                                survival_priority: SurvivalPriority::Ordinary,
                                enchant_slot_index: None,
                                enchant_name: None,
                            });
                            continue;
                        }

                        let is_duplicate_trap = enemy
                            .active_trap_keys
                            .iter()
                            .any(|k| k.eq_ignore_ascii_case(&card_key));
                        let (base, rationale) = if is_duplicate_trap {
                            (
                                0.5,
                                format!(
                                    "Non-stacking trap '{}' already active on {}",
                                    card.name, enemy.name
                                ),
                            )
                        } else if enemy.traps.is_empty() {
                            (
                                900.0 + card.buff_percentage * 800.0 + enemy.current_health * 0.05
                                    - (card.pip_cost as f64) * 10.0,
                                format!(
                                    "TrapEnemy on {}: existing_traps={}, buff={:.0}%",
                                    enemy.name,
                                    enemy.traps.len(),
                                    card.buff_percentage * 100.0
                                ),
                            )
                        } else {
                            (
                                200.0 + card.buff_percentage * 300.0,
                                format!(
                                    "TrapEnemy on {}: existing_traps={}, buff={:.0}%",
                                    enemy.name,
                                    enemy.traps.len(),
                                    card.buff_percentage * 100.0
                                ),
                            )
                        };
                        options.push(ScoredCombatOption {
                            decision: CombatDecision::PlayCard {
                                slot_index: card.slot_index,
                                total_cards,
                                target_index: enemy.pedestal_index,
                                spell_name: card.name.clone(),
                                estimated_damage: 0.0,
                                is_lethal: false,
                            },
                            score: base,
                            rationale,
                            survival_priority: SurvivalPriority::Ordinary,
                            enchant_slot_index: None,
                            enchant_name: None,
                        });
                    }
                }
                SpellCardType::DamageAoE => {
                    if forbid_aoe {
                        continue;
                    }
                    if require_dot && card.periodic_damage.is_none() {
                        continue;
                    }
                    let mut total_clamped = 0.0;
                    let mut total_raw_expected = 0.0;
                    let mut kills = 0usize;
                    for enemy in &alive_enemies {
                        let est = self.damage_estimate(card, &player.blades, enemy);
                        total_raw_expected += est.expected;
                        total_clamped += est.expected.min(enemy.current_health);
                        if est.can_finish(enemy) {
                            kills += 1;
                        }
                    }
                    let any_kill = kills > 0;
                    let all_heavily_warded = alive_enemies
                        .iter()
                        .all(|e| e.wards.iter().any(|&w| w >= 0.50));
                    let first_est = self.estimate_damage(card, &player.blades, alive_enemies[0]);
                    let acc = card.accuracy.clamp(0.0, 1.0);
                    let drain_heal = if card.drain_ratio > 0.0 && !forbid_healing {
                        (total_raw_expected * card.drain_ratio * acc).min(missing_hp)
                    } else {
                        0.0
                    };
                    let drain_bonus = if drain_heal > 0.0 && health_ratio < 0.30 {
                        if kills == alive_enemies.len() {
                            35_000.0 + drain_heal
                        } else {
                            30_000.0 + drain_heal
                        }
                    } else if drain_heal > 0.0 && health_ratio < 0.75 {
                        drain_heal * (1.0 - health_ratio) * 2.5
                    } else {
                        0.0
                    };
                    let score = (if kills == alive_enemies.len() {
                        25_000.0 + acc * 50.0 + total_clamped - (card.pip_cost as f64) * 5.0
                    } else if any_kill {
                        11_000.0 + acc * 50.0 + (kills as f64) * 2_000.0 + total_clamped
                    } else if alive_enemies.len() >= 2 && !all_heavily_warded {
                        4_000.0 + total_clamped * acc
                    } else if all_heavily_warded {
                        total_clamped * acc * 0.25
                    } else {
                        total_clamped * acc
                    }) + drain_bonus;
                    options.push(ScoredCombatOption {
                        decision: CombatDecision::PlayCard {
                            slot_index: card.slot_index,
                            total_cards,
                            target_index: 0,
                            spell_name: card.name.clone(),
                            estimated_damage: first_est,
                            is_lethal: any_kill,
                        },
                        score,
                        rationale: format!(
                            "DamageAoE: enemies={}, kills={kills}, total_est={total_clamped:.0}, all_warded={all_heavily_warded}",
                            alive_enemies.len()
                        ),
                        survival_priority: SurvivalPriority::Ordinary,
                        enchant_slot_index: None,
                        enchant_name: None,
                    });
                }
                SpellCardType::DamageSingle | SpellCardType::DamageOverTime => {
                    if require_dot && card.card_type != SpellCardType::DamageOverTime {
                        continue;
                    }
                    for enemy in &alive_enemies {
                        let est = self.damage_estimate(card, &player.blades, enemy);
                        let clamped = est.expected.min(enemy.current_health);
                        let is_lethal = est.can_finish(enemy);
                        let has_heavy_ward = enemy.wards.iter().any(|&w| w >= 0.50);
                        let enemy_low_hp_bonus =
                            (1.0 - (enemy.current_health / enemy.max_health.max(1.0))) * 10.0;
                        let acc = card.accuracy.clamp(0.0, 1.0);
                        let drain_heal = if card.drain_ratio > 0.0 && !forbid_healing {
                            (est.expected * card.drain_ratio * acc).min(missing_hp)
                        } else {
                            0.0
                        };
                        let drain_bonus = if drain_heal > 0.0 && health_ratio < 0.30 {
                            if is_lethal {
                                45_000.0 + drain_heal
                            } else {
                                30_000.0 + drain_heal
                            }
                        } else if drain_heal > 0.0 && health_ratio < 0.75 {
                            drain_heal * (1.0 - health_ratio) * 2.5
                        } else {
                            0.0
                        };
                        let score = (if is_lethal {
                            10_000.0 + acc * 50.0 - (card.pip_cost as f64) * 5.0 + clamped * 0.001
                        } else if require_dot && card.card_type == SpellCardType::DamageOverTime {
                            8_000.0 + card.base_damage * acc + enemy_low_hp_bonus
                        } else {
                            let ward_factor = if has_heavy_ward && card.pip_cost >= 3 {
                                0.15
                            } else {
                                1.0
                            };
                            let ward_pop_bonus = if has_heavy_ward && card.is_pip_free() {
                                150.0
                            } else {
                                0.0
                            };
                            clamped * acc * ward_factor
                                + ward_pop_bonus
                                + enemy_low_hp_bonus
                                + 0.01 * card.base_damage
                        }) + drain_bonus;
                        options.push(ScoredCombatOption {
                            decision: CombatDecision::PlayCard {
                                slot_index: card.slot_index,
                                total_cards,
                                target_index: enemy.pedestal_index,
                                spell_name: card.name.clone(),
                                estimated_damage: est.expected,
                                is_lethal,
                            },
                            score,
                            rationale: format!(
                                "Attack {} on {}: est={:.0}, lethal={is_lethal}, heavy_ward={has_heavy_ward}",
                                card.name, enemy.name, est.expected
                            ),
                            survival_priority: SurvivalPriority::Ordinary,
                            enchant_slot_index: None,
                            enchant_name: None,
                        });
                    }
                }
                SpellCardType::EnchantDamage => {}
            }
        }

        // Suppress slow 4-click two-card enchant combos when < 4.0s remain in the planning timer
        let allow_two_card_enchants = self
            .planning_seconds_remaining
            .map_or(true, |secs| secs >= 4.0);

        // Evaluate two-card Enchant + Card pairings (Damage Enchants AND Buff Enchants like Sharpened Blade / Potent Trap)
        if allow_two_card_enchants {
            for enchant in affordable
                .iter()
                .filter(|c| c.card_type == SpellCardType::EnchantDamage)
            {
                if enchant.is_buff_enchant {
                    let buff_bonus = enchant.buff_percentage.max(0.10);
                    let enchant_stem = enchant.effective_source_key();
                    for base_card in &affordable {
                        if base_card.slot_index == enchant.slot_index {
                            continue;
                        }
                        if base_card.card_type == SpellCardType::BladeSelf
                            && !forbid_blades
                            && !base_card.is_aura
                            && !base_card.is_global
                            && enchant_stem.contains("blade")
                        {
                            let enchanted_key = format!(
                                "enchanted:{}+{}",
                                enchant_stem,
                                base_card.effective_source_key()
                            );
                            if player
                                .active_blade_keys
                                .iter()
                                .any(|k| k.eq_ignore_ascii_case(&enchanted_key))
                            {
                                continue;
                            }
                            let total_buff = base_card.buff_percentage + buff_bonus;
                            let raw_score = if player.blades.len() < 2 {
                                1_500.0 + total_buff * 1_000.0 - (base_card.pip_cost as f64) * 10.0
                            } else if player.blades.len() == 2 {
                                350.0 + total_buff * 500.0
                            } else {
                                50.0 + total_buff * 100.0
                            };
                            options.push(ScoredCombatOption {
                                decision: CombatDecision::PlayCard {
                                    slot_index: base_card.slot_index,
                                    total_cards,
                                    target_index: player.pedestal_index,
                                    spell_name: base_card.name.clone(),
                                    estimated_damage: 0.0,
                                    is_lethal: false,
                                },
                                score: raw_score * follow_up_factor,
                                rationale: format!(
                                    "Enchanted Blade {}+{}: buff={:.0}% (stacks separately)",
                                    enchant.name,
                                    base_card.name,
                                    total_buff * 100.0
                                ),
                                survival_priority: SurvivalPriority::Ordinary,
                                enchant_slot_index: Some(enchant.slot_index),
                                enchant_name: Some(enchant.name.clone()),
                            });
                        } else if base_card.card_type == SpellCardType::TrapEnemy
                            && !forbid_traps
                            && base_card.converts_to_school.is_none()
                            && enchant_stem.contains("trap")
                        {
                            let enchanted_key = format!(
                                "enchanted:{}+{}",
                                enchant_stem,
                                base_card.effective_source_key()
                            );
                            let total_buff = base_card.buff_percentage + buff_bonus;
                            for enemy in &alive_enemies {
                                if enemy
                                    .active_trap_keys
                                    .iter()
                                    .any(|k| k.eq_ignore_ascii_case(&enchanted_key))
                                {
                                    continue;
                                }
                                let score = if enemy.traps.len() <= 1 {
                                    900.0 + total_buff * 800.0 + enemy.current_health * 0.05
                                        - (base_card.pip_cost as f64) * 10.0
                                } else {
                                    200.0 + total_buff * 300.0
                                };
                                options.push(ScoredCombatOption {
                                    decision: CombatDecision::PlayCard {
                                        slot_index: base_card.slot_index,
                                        total_cards,
                                        target_index: enemy.pedestal_index,
                                        spell_name: base_card.name.clone(),
                                        estimated_damage: 0.0,
                                        is_lethal: false,
                                    },
                                    score,
                                    rationale: format!(
                                        "Enchanted Trap {}+{} on {}: buff={:.0}% (stacks separately)",
                                        enchant.name,
                                        base_card.name,
                                        enemy.name,
                                        total_buff * 100.0
                                    ),
                                    survival_priority: SurvivalPriority::Ordinary,
                                    enchant_slot_index: Some(enchant.slot_index),
                                    enchant_name: Some(enchant.name.clone()),
                                });
                            }
                        }
                    }
                    continue;
                }

                let enchant_bonus = if enchant.base_damage > 0.0 {
                    enchant.base_damage
                } else {
                    enchant.buff_percentage
                };
                if enchant_bonus <= 0.0 {
                    continue;
                }
                for base_card in &affordable {
                    if !matches!(
                        base_card.card_type,
                        SpellCardType::DamageSingle
                            | SpellCardType::DamageAoE
                            | SpellCardType::DamageOverTime
                    ) {
                        continue;
                    }
                    if require_dot
                        && base_card.card_type != SpellCardType::DamageOverTime
                        && base_card.periodic_damage.is_none()
                    {
                        continue;
                    }
                    let Some(enchanted) = base_card.with_flat_damage_enchant(enchant_bonus as u32)
                    else {
                        continue;
                    };

                    if enchanted.card_type == SpellCardType::DamageAoE {
                        let mut total_clamped = 0.0;
                        let mut total_raw_expected = 0.0;
                        let mut kills = 0usize;
                        for enemy in &alive_enemies {
                            let est = self.damage_estimate(&enchanted, &player.blades, enemy);
                            total_raw_expected += est.expected;
                            total_clamped += est.expected.min(enemy.current_health);
                            if est.can_finish(enemy) {
                                kills += 1;
                            }
                        }
                        let any_kill = kills > 0;
                        let all_heavily_warded = alive_enemies
                            .iter()
                            .all(|e| e.wards.iter().any(|&w| w >= 0.50));
                        let first_est =
                            self.estimate_damage(&enchanted, &player.blades, alive_enemies[0]);
                        let acc = enchanted.accuracy.clamp(0.0, 1.0);
                        let drain_heal = if enchanted.drain_ratio > 0.0 && !forbid_healing {
                            (total_raw_expected * enchanted.drain_ratio * acc).min(missing_hp)
                        } else {
                            0.0
                        };
                        let drain_bonus = if drain_heal > 0.0 && health_ratio < 0.30 {
                            if kills == alive_enemies.len() {
                                35_000.0 + drain_heal
                            } else {
                                30_000.0 + drain_heal
                            }
                        } else if drain_heal > 0.0 && health_ratio < 0.75 {
                            drain_heal * (1.0 - health_ratio) * 2.5
                        } else {
                            0.0
                        };
                        let score = (if kills == alive_enemies.len() {
                            25_000.0 + acc * 50.0 + total_clamped
                                - (enchanted.pip_cost as f64) * 5.0
                        } else if any_kill {
                            11_000.0 + acc * 50.0 + (kills as f64) * 2_000.0 + total_clamped
                        } else if alive_enemies.len() >= 2 && !all_heavily_warded {
                            4_000.0 + total_clamped * acc
                        } else if all_heavily_warded {
                            total_clamped * acc * 0.25
                        } else {
                            total_clamped * acc
                        }) + drain_bonus;
                        options.push(ScoredCombatOption {
                            decision: CombatDecision::PlayCard {
                                slot_index: enchanted.slot_index,
                                total_cards,
                                target_index: 0,
                                spell_name: enchanted.name.clone(),
                                estimated_damage: first_est,
                                is_lethal: any_kill,
                            },
                            score,
                            rationale: format!(
                                "Enchanted AoE {}+{}: kills={kills}, total_est={total_clamped:.0}",
                                enchant.name, enchanted.name
                            ),
                            survival_priority: SurvivalPriority::Ordinary,
                            enchant_slot_index: Some(enchant.slot_index),
                            enchant_name: Some(enchant.name.clone()),
                        });
                    } else {
                        for enemy in &alive_enemies {
                            let est = self.damage_estimate(&enchanted, &player.blades, enemy);
                            let clamped = est.expected.min(enemy.current_health);
                            let is_lethal = est.can_finish(enemy);
                            let has_heavy_ward = enemy.wards.iter().any(|&w| w >= 0.50);
                            let enemy_low_hp_bonus =
                                (1.0 - (enemy.current_health / enemy.max_health.max(1.0))) * 10.0;
                            let acc = enchanted.accuracy.clamp(0.0, 1.0);
                            let drain_heal = if enchanted.drain_ratio > 0.0 && !forbid_healing {
                                (est.expected * enchanted.drain_ratio * acc).min(missing_hp)
                            } else {
                                0.0
                            };
                            let drain_bonus = if drain_heal > 0.0 && health_ratio < 0.30 {
                                if is_lethal {
                                    45_000.0 + drain_heal
                                } else {
                                    30_000.0 + drain_heal
                                }
                            } else if drain_heal > 0.0 && health_ratio < 0.75 {
                                drain_heal * (1.0 - health_ratio) * 2.5
                            } else {
                                0.0
                            };
                            let score = (if is_lethal {
                                10_000.0 + acc * 50.0 - (enchanted.pip_cost as f64) * 5.0
                                    + clamped * 0.001
                            } else if require_dot
                                && enchanted.card_type == SpellCardType::DamageOverTime
                            {
                                8_000.0 + enchanted.base_damage * acc + enemy_low_hp_bonus
                            } else {
                                let ward_factor = if has_heavy_ward && enchanted.pip_cost >= 3 {
                                    0.15
                                } else {
                                    1.0
                                };
                                clamped * acc * ward_factor
                                    + enemy_low_hp_bonus
                                    + 0.01 * enchanted.base_damage
                            }) + drain_bonus;
                            options.push(ScoredCombatOption {
                                decision: CombatDecision::PlayCard {
                                    slot_index: enchanted.slot_index,
                                    total_cards,
                                    target_index: enemy.pedestal_index,
                                    spell_name: enchanted.name.clone(),
                                    estimated_damage: est.expected,
                                    is_lethal,
                                },
                                score,
                                rationale: format!(
                                    "Enchanted {}+{} on {}: est={:.0}, lethal={is_lethal}",
                                    enchant.name, enchanted.name, enemy.name, est.expected
                                ),
                                survival_priority: SurvivalPriority::Ordinary,
                                enchant_slot_index: Some(enchant.slot_index),
                                enchant_name: Some(enchant.name.clone()),
                            });
                        }
                    }
                }
            }
        }

        // Credit one prospective tick for planning, never as an immediate kill or heal.
        for option in &mut options {
            let CombatDecision::PlayCard {
                slot_index,
                target_index,
                ..
            } = option.decision
            else {
                continue;
            };
            let Some(card) = affordable.iter().find(|c| c.slot_index == slot_index) else {
                continue;
            };
            if !matches!(
                card.card_type,
                SpellCardType::DamageSingle
                    | SpellCardType::DamageOverTime
                    | SpellCardType::DamageAoE
            ) {
                continue;
            }
            let tick = card
                .periodic_damage
                .as_ref()
                .map_or(0.0, PeriodicEffect::average_tick);
            let damage_credit: f64 = alive_enemies
                .iter()
                .filter(|e| {
                    card.card_type == SpellCardType::DamageAoE || e.pedestal_index == target_index
                })
                .map(|e| {
                    tick.min(
                        (e.current_health - self.damage_estimate(card, &player.blades, e).expected)
                            .max(0.0),
                    )
                })
                .sum();
            let healing = (card.heal_amount
                + card
                    .periodic_self_heal
                    .as_ref()
                    .map_or(0.0, PeriodicEffect::average_tick))
            .min(missing_hp);
            if damage_credit > 0.0 || healing > 0.0 {
                let urgent = health_ratio
                    < if incoming_threat_pressure >= 6.0 {
                        0.45
                    } else {
                        0.30
                    };
                // A small heal should not outrank an immediate finishing hit just
                // because the card also has a caster-healing component.
                let rescue = if urgent && card.heal_amount > 0.0 {
                    (20.0 * healing).min(4_000.0)
                } else {
                    0.0
                };
                option.score +=
                    card.accuracy * (damage_credit + healing * (1.0 - health_ratio) + rescue);
                option.rationale.push_str(&format!("; prospective damage tick={damage_credit:.1}, usable self-heal through one tick={healing:.1}"));
            }
        }
        options.push(ScoredCombatOption {
            decision: CombatDecision::Pass {
                reason: String::from("Passing to accumulate pips for high-value spell next round"),
            },
            score: 1.0,
            rationale: String::from("Pass baseline"),
            survival_priority: SurvivalPriority::Ordinary,
            enchant_slot_index: None,
            enchant_name: None,
        });

        if health_ratio <= 0.60 {
            let mut heals: Vec<_> = affordable.iter().copied().filter(|card| {
                !forbid_healing && card.heal_amount.min(missing_hp) >= 1.0 && card.accuracy > 0.0
                    && options.iter().any(|option| matches!(option.decision,
                        CombatDecision::PlayCard { slot_index, .. } if slot_index == card.slot_index))
            }).collect();
            let best_heal = heals
                .iter()
                .map(|card| card.heal_amount.min(missing_hp) as u32)
                .max();
            heals.retain(|card| Some(card.heal_amount.min(missing_hp) as u32) == best_heal);
            let pressured = self
                .health_policy
                .pressured(health_ratio, incoming_threat_pressure);
            for option in &mut options {
                let CombatDecision::PlayCard {
                    slot_index,
                    target_index,
                    ..
                } = option.decision
                else {
                    continue;
                };
                let Some(card) = affordable.iter().find(|card| card.slot_index == slot_index)
                else {
                    continue;
                };
                let attack = matches!(
                    card.card_type,
                    SpellCardType::DamageSingle
                        | SpellCardType::DamageAoE
                        | SpellCardType::DamageOverTime
                );
                let mut kills = 0;
                let mut drain = 0.0;
                if attack && card.base_damage > 0.0 {
                    for enemy in alive_enemies.iter().filter(|enemy| {
                        card.card_type == SpellCardType::DamageAoE
                            || enemy.pedestal_index == target_index
                    }) {
                        let landed = self.damage_estimate(card, &player.blades, enemy);
                        kills += usize::from(landed.can_finish(enemy));
                        if !forbid_healing {
                            drain +=
                                landed.without_crit.min(enemy.current_health) * card.drain_ratio;
                        }
                    }
                }
                let heal = (card.heal_amount + drain).min(missing_hp) as u32;
                // An unobserved enchanted replacement, uncertain hit, or lethal
                // enemy-first order cannot displace a heal as a safe victory.
                if kills == alive_enemies.len()
                    && card.accuracy == 1.0
                    && option.enchant_slot_index.is_none()
                    && self
                        .max_damage_before_action
                        .is_some_and(|loss| f64::from(loss) < player.current_health)
                {
                    option.survival_priority = SurvivalPriority::ImmediateVictory;
                    option.rationale.push_str("; immediate hit can finish every opponent within the verified pre-cast damage bound");
                } else if health_ratio <= self.health_policy.emergency_health_ratio
                    && !forbid_healing
                    && heal > 0
                    && card.accuracy > 0.0
                {
                    option.survival_priority = SurvivalPriority::ImmediateHeal(heal);
                    option.rationale.push_str(&format!(
                        "; emergency recovery of {heal} immediate HP on resolution"
                    ));
                } else if !heals.is_empty()
                    && matches!(
                        card.card_type,
                        SpellCardType::BladeSelf | SpellCardType::TrapEnemy
                    )
                    && card.converts_to_school.is_none()
                {
                    if pressured {
                        option.survival_priority = SurvivalPriority::DeferredSetup;
                        option.rationale.push_str("; defer setup while a direct heal is available against high enemy pip pressure");
                    } else if pips.is_some_and(|pool| {
                        heals
                            .iter()
                            .all(|heal| pool.costs_conflict(card, heal, self.player_school))
                    }) {
                        option.survival_priority = SurvivalPriority::DeferredSetup;
                        option.rationale.push_str("; spending these pips would leave the strongest available direct heal unaffordable");
                    }
                } else if pressured && !forbid_healing && heal > 0 && card.accuracy > 0.0 {
                    option.rationale.push_str(&format!("; restores {heal} immediate HP under enemy pip pressure of {incoming_threat_pressure:.1}"));
                }
            }
        }

        let rank_options = |a: &ScoredCombatOption, b: &ScoredCombatOption| {
            b.compare_rank(a)
                .then_with(|| match (&a.decision, &b.decision) {
                    (
                        CombatDecision::PlayCard {
                            slot_index: sa,
                            target_index: ta,
                            ..
                        },
                        CombatDecision::PlayCard {
                            slot_index: sb,
                            target_index: tb,
                            ..
                        },
                    ) => sa.cmp(sb).then_with(|| ta.cmp(tb)),
                    (CombatDecision::PlayCard { .. }, CombatDecision::Pass { .. }) => {
                        core::cmp::Ordering::Less
                    }
                    (CombatDecision::Pass { .. }, CombatDecision::PlayCard { .. }) => {
                        core::cmp::Ordering::Greater
                    }
                    _ => core::cmp::Ordering::Equal,
                })
        };
        options.sort_by(rank_options);
        let Some((allies, friendly_slots)) = party else {
            return options;
        };
        let Some(preferred) = options.first().cloned() else {
            return options;
        };
        let setup = match &preferred.decision {
            CombatDecision::Pass { .. } => None,
            CombatDecision::PlayCard {
                slot_index,
                spell_name,
                ..
            } if preferred.enchant_slot_index.is_none()
                && affordable
                    .iter()
                    .any(|c| c.slot_index == *slot_index && c.is_plain_offensive_setup()) =>
            {
                Some(spell_name)
            }
            _ => return options,
        };
        for card in affordable {
            if card.card_type != SpellCardType::HealSelf
                || card.periodic_self_heal.is_some()
                || card.heal_amount <= 0.0
                || card.accuracy <= 0.0
                || !friendly_slots.contains(&card.slot_index)
            {
                continue;
            }
            for ally in allies
                .iter()
                .filter(|a| a.is_alive && a.current_health > 0.0 && a.current_health < a.max_health)
            {
                let ratio = ally.health_ratio();
                let critical = ratio <= self.health_policy.emergency_health_ratio;
                if setup.is_some()
                    && !critical
                    && !self
                        .health_policy
                        .pressured(ratio, incoming_threat_pressure)
                {
                    continue;
                }
                let mut option = Self::heal_option(
                    card,
                    ally,
                    total_cards,
                    incoming_threat_pressure,
                    "HealAlly",
                );
                let gain = card.heal_amount.min(ally.max_health - ally.current_health) as u32;
                if gain == 0 {
                    continue;
                }
                if critical {
                    option.survival_priority = SurvivalPriority::ImmediateHeal(gain);
                }
                if let Some(spell) = setup {
                    let basis = if critical {
                        "critical ally HP"
                    } else {
                        "low ally HP under enemy pip pressure"
                    };
                    option.rationale.push_str(&format!(
                        "; defer {spell} for {gain} immediate HP on resolution ({basis})"
                    ));
                }
                if option.compare_rank(&preferred).is_gt() {
                    options.push(option);
                }
            }
        }
        options.sort_by(rank_options);
        options
    }
}

#[cfg(test)]
mod encounter_triage_tests {
    use super::*;
    use maelstrom_core::recording_env::FieldProvenance;

    fn sample_hand() -> Vec<CombatCardCandidate> {
        let mut sweep =
            CombatCardCandidate::new(0, "Sweep", MagicSchool::Storm, 4, SpellCardType::DamageAoE);
        sweep.base_damage = 350.0;
        sweep.accuracy = 0.90;

        let mut strike = CombatCardCandidate::new(
            1,
            "Strike",
            MagicSchool::Storm,
            3,
            SpellCardType::DamageSingle,
        );
        strike.base_damage = 320.0;
        strike.accuracy = 0.95;

        let mut mend =
            CombatCardCandidate::new(2, "Mend", MagicSchool::Life, 2, SpellCardType::HealSelf);
        mend.heal_amount = 450.0;
        mend.accuracy = 1.0;

        let mut ward = CombatCardCandidate::new(
            3,
            "Pilot Ward",
            MagicSchool::Ice,
            0,
            SpellCardType::ShieldSelf,
        );
        ward.buff_percentage = 0.50;
        ward.accuracy = 1.0;

        alloc::vec![sweep, strike, mend, ward]
    }

    fn sample_combatants() -> (CombatantState, Vec<CombatantState>, Vec<CombatantState>) {
        let mut player = CombatantState::new(0, "wizard-self", MagicSchool::Storm, 900.0);
        player.max_health = 1000.0;
        let mut sentinel = CombatantState::new(4, "boss-sentinel", MagicSchool::Fire, 650.0);
        sentinel.max_health = 1000.0;
        let mut minion = CombatantState::new(5, "minion-raider", MagicSchool::Fire, 500.0);
        minion.max_health = 600.0;
        let mut ally = CombatantState::new(1, "ally-escort", MagicSchool::Life, 850.0);
        ally.max_health = 1000.0;
        (player, alloc::vec![sentinel, minion], alloc::vec![ally])
    }

    #[test]
    fn beacon_watch_four_arm_multi_cue_triage() {
        let eval = CombatTurnEvaluator::new(MagicSchool::Storm, 1.0);
        let pips = CombatPips::new(4, 2, 0);
        let hand = sample_hand();
        let (player, enemies, allies) = sample_combatants();
        let empty_dists = BTreeMap::new();

        // Arm 1: Clean baseline (no interrupt, healthy ally) -> Sweep wins.
        let baseline = eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &[],
                    mitigation_expiries: &[],
                    party_vitals: &[],
                    outcome_distributions: &empty_dists,
                },
            )
            .expect("baseline");
        assert!(matches!(
            &baseline[0].decision,
            CombatDecision::PlayCard { spell_name, .. } if spell_name == "Sweep"
        ));

        // Arm 2: Telegraphed pre-hit lethal Sweep interrupt -> Sweep vetoed, Strike wins.
        let intr = [OrderedInterruptSpec {
            order_index: 0,
            actor_id: String::from("boss-sentinel"),
            trigger_kind: String::from("pre-hit-sweep"),
            effect_summary: String::from("lethal counter on AoE sweep"),
            lethal_if_triggered: true,
            provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
        }];
        let interrupted = eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &intr,
                    mitigation_expiries: &[],
                    party_vitals: &[],
                    outcome_distributions: &empty_dists,
                },
            )
            .expect("interrupted");
        assert!(
            !interrupted.iter().any(|o| matches!(
                &o.decision,
                CombatDecision::PlayCard { spell_name, .. } if spell_name == "Sweep"
            )),
            "Sweep must be vetoed under lethal pre-hit-sweep interrupt"
        );
        assert!(matches!(
            &interrupted[0].decision,
            CombatDecision::PlayCard { spell_name, .. } if spell_name == "Strike"
        ));

        // Arm 3: Wounded escort ally (180/1000 HP, incoming_pressure=0.75) -> Mend on ally wins.
        let vitals = [PartyVitalEntry {
            actor_id: String::from("ally-escort"),
            is_self: false,
            hp: 180,
            max_hp: 1000,
            incoming_pressure: 0.75,
            provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
        }];
        let wounded_ally = eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &intr,
                    mitigation_expiries: &[],
                    party_vitals: &vitals,
                    outcome_distributions: &empty_dists,
                },
            )
            .expect("wounded ally");
        assert!(matches!(
            &wounded_ally[0].decision,
            CombatDecision::PlayCard { spell_name, target_index: 1, .. } if spell_name == "Mend"
        ));

        // Arm 4: Validated OutcomeDistribution ranks by win_prob - loss_prob; invalid fails closed.
        let mut dists = BTreeMap::new();
        dists.insert(
            (1, 4), // Strike -> Sentinel
            OutcomeDistribution {
                horizon_turns: 3,
                win_prob: 0.583,
                loss_prob: 0.054,
                ongoing_prob: 0.363,
                unknown_prob: 0.0,
                ruleset_id: String::from("beacon-escort-v1"),
                opponent_assumptions: alloc::vec![String::from("telegraphed-interrupt")],
            },
        );
        dists.insert(
            (1, 5), // Strike -> Minion
            OutcomeDistribution {
                horizon_turns: 3,
                win_prob: 0.300,
                loss_prob: 0.150,
                ongoing_prob: 0.550,
                unknown_prob: 0.0,
                ruleset_id: String::from("beacon-escort-v1"),
                opponent_assumptions: alloc::vec![String::from("telegraphed-interrupt")],
            },
        );
        let ranked = eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &intr,
                    mitigation_expiries: &[],
                    party_vitals: &[],
                    outcome_distributions: &dists,
                },
            )
            .expect("ranked");
        assert!(matches!(
            &ranked[0].decision,
            CombatDecision::PlayCard { spell_name, target_index: 4, .. } if spell_name == "Strike"
        ));

        // Fail-closed check on malformed probability simplex.
        let mut bad_dists = BTreeMap::new();
        bad_dists.insert(
            (1, 4),
            OutcomeDistribution {
                horizon_turns: 3,
                win_prob: 0.9,
                loss_prob: 0.5,
                ongoing_prob: 0.0,
                unknown_prob: 0.0,
                ruleset_id: String::from("bad"),
                opponent_assumptions: Vec::new(),
            },
        );
        assert!(eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &[],
                    mitigation_expiries: &[],
                    party_vitals: &[],
                    outcome_distributions: &bad_dists,
                },
            )
            .is_err());
    }

    /// Grounding pass on f340acb5: a forecast covering only the strike must not outrank the
    /// urgent ally heal, and an expiring player ward boosts the shield (rule 2 had no test).
    #[test]
    fn partial_forecasts_do_not_override_survival_and_expiring_ward_boosts_shield() {
        let eval = CombatTurnEvaluator::new(MagicSchool::Storm, 1.0);
        let pips = CombatPips::new(4, 2, 0);
        let hand = sample_hand();
        let (player, enemies, allies) = sample_combatants();
        let vitals = [PartyVitalEntry {
            actor_id: String::from("ally-escort"),
            is_self: false,
            hp: 180,
            max_hp: 1000,
            incoming_pressure: 0.75,
            provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
        }];
        let mut dists = BTreeMap::new();
        dists.insert(
            (1, 4),
            OutcomeDistribution {
                horizon_turns: 3,
                win_prob: 0.05,
                loss_prob: 0.60,
                ongoing_prob: 0.35,
                unknown_prob: 0.0,
                ruleset_id: String::from("partial"),
                opponent_assumptions: Vec::new(),
            },
        );
        let ranked = eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &[],
                    mitigation_expiries: &[],
                    party_vitals: &vitals,
                    outcome_distributions: &dists,
                },
            )
            .expect("ranked");
        assert!(
            matches!(
                &ranked[0].decision,
                CombatDecision::PlayCard { spell_name, target_index: 1, .. } if spell_name == "Mend"
            ),
            "urgent heal must stay first: {:?}",
            ranked[0].decision
        );

        // The boost only raises a ShieldSelf option that is already generated; a healthy player
        // (hp >= 85%, low threat) gets no shield option at all, so use a wounded player here.
        let mut wounded = player.clone();
        wounded.current_health = 600.0;
        let empty = BTreeMap::new();
        let ward_score = |expiries: &[MitigationExpiry]| {
            eval.evaluate_encounter_options(
                Some(&pips),
                &hand,
                &wounded,
                &enemies,
                &allies,
                &[2],
                &EncounterTriageContext {
                    ordered_interrupts: &[],
                    mitigation_expiries: expiries,
                    party_vitals: &[],
                    outcome_distributions: &empty,
                },
            )
            .expect("ward eval")
            .into_iter()
            .find(|o| matches!(&o.decision, CombatDecision::PlayCard { spell_name, .. } if spell_name == "Pilot Ward"))
            .map(|o| o.score)
        };
        let expiring = [MitigationExpiry {
            subject_id: String::from("wizard-self"),
            label: String::from("ward"),
            remaining_turns: 1,
            absorption_pct: 0.5,
            provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
        }];
        let base = ward_score(&[]).expect("ward option present");
        let boosted = ward_score(&expiring).expect("ward option present");
        assert!(boosted > base, "base {base}, boosted {boosted}");
    }

    #[test]
    fn multi_window_arbiter_combat_driver_routes_two_fights_with_zero_cross_window_bleed() {
        use maelstrom_core::recording_env::{
            ClockAlignment, ConsequenceSource, FieldProvenance, LegalActionCandidate,
            NeutralRecordedObservation, ObservationBinding, RecordedAssetKind, RecordedAssetRef,
            RecordedEncounterProvider, RecordedFrameRecord, RecordingManifest, ReplayModalityMask,
            ReplayNamespace, ScorerTruthLabel, ViewportMetadata,
        };

        let digest_a: String = core::iter::repeat('a').take(64).collect();
        let make_frame = |ns: &ReplayNamespace,
                          session: &str,
                          window: &str,
                          encounter: &str,
                          t: u64,
                          rev: u64,
                          ally_hp: u32,
                          ally_pressure: f64,
                          lethal_sweep: bool,
                          candidates: Vec<(&str, &str)>,
                          filmed_action: &str,
                          filmed_target: &str|
         -> RecordedFrameRecord {
            let binding = ObservationBinding {
                target_session_id: session.into(),
                target_window_id: window.into(),
                encounter_id: encounter.into(),
                actor_id: "wizard-self".into(),
                round: Some(rev as u32),
                revision: rev,
                card_instance_id: None,
            };
            let clock = ClockAlignment {
                source_clock_ms: t,
                virtual_time_ms: t,
                uncertainty_ms: 4,
                gap_ms: 0,
            };
            let interrupts = if lethal_sweep {
                vec![OrderedInterruptSpec {
                    order_index: 0,
                    actor_id: "boss-sentinel".into(),
                    trigger_kind: "pre-hit-sweep-aoe".into(),
                    effect_summary: "lethal AoE counter".into(),
                    lethal_if_triggered: true,
                    provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
                }]
            } else {
                Vec::new()
            };
            let obs = NeutralRecordedObservation {
                replay_namespace: ns.clone(),
                binding: binding.clone(),
                clock,
                modalities: ReplayModalityMask::default(),
                in_combat: Some(true),
                entities: Vec::new(),
                party_vitals: vec![PartyVitalEntry {
                    actor_id: "ally-escort".into(),
                    is_self: false,
                    hp: ally_hp,
                    max_hp: 1000,
                    incoming_pressure: ally_pressure,
                    provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
                }],
                ordered_interrupts: interrupts,
                mitigation_expiries: Vec::new(),
                legal_action_candidates: candidates
                    .into_iter()
                    .map(|(aid, tid)| LegalActionCandidate {
                        action_id: aid.into(),
                        label: aid.into(),
                        card_instance_id: None,
                        target_actor_id: Some(tid.into()),
                        legal: true,
                        provenance: FieldProvenance::observed("beacon-adapter", 0, 1.0),
                    })
                    .collect(),
                ui_tree_nodes: Vec::new(),
                events: Vec::new(),
                field_provenance: BTreeMap::new(),
                raw_unknown_fields: BTreeMap::new(),
            };
            RecordedFrameRecord {
                frame_id: format!("{window}-f-{t}"),
                clock,
                binding,
                asset_ids: vec!["png-0".into()],
                pixel_observation: Some(obs),
                ui_tree_observation: None,
                telemetry_observation: None,
                raw_unknown_fields: BTreeMap::new(),
                scorer_truth: Some(ScorerTruthLabel {
                    decision_time_ms: t,
                    filmed_action_id: filmed_action.into(),
                    filmed_target_actor_id: Some(filmed_target.into()),
                    observed_outcome: "win".into(),
                    horizon_turns: 2,
                }),
            }
        };

        let make_provider = |session: &str,
                             window: &str,
                             frames: Vec<RecordedFrameRecord>|
         -> RecordedEncounterProvider {
            let mut hashes = BTreeMap::new();
            hashes.insert("png-0".into(), digest_a.clone());
            let manifest = RecordingManifest {
                schema_version: 1,
                session_id: session.into(),
                target_window_id: window.into(),
                game_id: "wizard101".into(),
                viewport: ViewportMetadata {
                    width: 1280,
                    height: 720,
                    dpi: 96,
                    build_id: "beacon-two-window".into(),
                    schema_version: 1,
                },
                assets: vec![RecordedAssetRef {
                    asset_id: "png-0".into(),
                    relative_path: "frames/0.png".into(),
                    sha256: digest_a.clone(),
                    kind: RecordedAssetKind::VideoChunk,
                    byte_len: 256,
                }],
                frames,
            };
            RecordedEncounterProvider::import(manifest, &hashes).expect("import provider")
        };

        let ns_a = ReplayNamespace::new("sess-alpha").expect("ns a");
        let ns_b = ReplayNamespace::new("sess-beta").expect("ns b");
        let prov_a = make_provider(
            "sess-alpha",
            "win-alpha",
            vec![
                // Round 1: lethal AoE interrupt + critically wounded escort -> Mend ally-escort.
                make_frame(
                    &ns_a,
                    "sess-alpha",
                    "win-alpha",
                    "enc-alpha",
                    1000,
                    1,
                    180,
                    0.75,
                    true,
                    vec![
                        ("sweep:boss-sentinel", "boss-sentinel"),
                        ("strike:boss-sentinel", "boss-sentinel"),
                        ("mend:ally-escort", "ally-escort"),
                    ],
                    "mend:ally-escort",
                    "ally-escort",
                ),
                // Round 2: escort healed (900/1000, low pressure) -> Strike boss-sentinel.
                make_frame(
                    &ns_a,
                    "sess-alpha",
                    "win-alpha",
                    "enc-alpha",
                    2000,
                    2,
                    900,
                    0.10,
                    true,
                    vec![
                        ("sweep:boss-sentinel", "boss-sentinel"),
                        ("strike:boss-sentinel", "boss-sentinel"),
                        ("mend:ally-escort", "ally-escort"),
                    ],
                    "strike:boss-sentinel",
                    "boss-sentinel",
                ),
            ],
        );
        let prov_b = make_provider(
            "sess-beta",
            "win-beta",
            vec![
                make_frame(
                    &ns_b,
                    "sess-beta",
                    "win-beta",
                    "enc-beta",
                    1000,
                    1,
                    950,
                    0.05,
                    false,
                    vec![("strike:boss-warden", "boss-warden")],
                    "strike:boss-warden",
                    "boss-warden",
                ),
                make_frame(
                    &ns_b,
                    "sess-beta",
                    "win-beta",
                    "enc-beta",
                    2000,
                    2,
                    920,
                    0.05,
                    false,
                    vec![("strike:boss-warden", "boss-warden")],
                    "strike:boss-warden",
                    "boss-warden",
                ),
            ],
        );

        let mut arbiter = MultiWindowEncounterArbiter::new();
        arbiter.register_window(prov_a).expect("reg a");
        arbiter.register_window(prov_b).expect("reg b");

        let eval = CombatTurnEvaluator::new(MagicSchool::Storm, 1.0);
        let pips = CombatPips::new(4, 2, 0);
        let (player, enemies_a, allies_a) = sample_combatants();
        let mut boss_b = CombatantState::new(4, "boss-warden", MagicSchool::Ice, 900.0);
        boss_b.max_health = 900.0;
        let enemies_b = [boss_b];
        let mut ally_b = CombatantState::new(1, "ally-escort", MagicSchool::Life, 950.0);
        ally_b.max_health = 1000.0;
        let allies_b = [ally_b];

        let hand_a = sample_hand();
        let mut strike_b = CombatCardCandidate::new(
            0,
            "Strike",
            MagicSchool::Storm,
            3,
            SpellCardType::DamageSingle,
        );
        strike_b.base_damage = 550.0;
        strike_b.accuracy = 0.95;
        let hand_b = alloc::vec![strike_b];

        let mut bind_a = BTreeMap::new();
        bind_a.insert(
            (0, 4),
            ("sweep:boss-sentinel".into(), Some("boss-sentinel".into())),
        );
        bind_a.insert(
            (1, 4),
            ("strike:boss-sentinel".into(), Some("boss-sentinel".into())),
        );
        bind_a.insert(
            (2, 1),
            ("mend:ally-escort".into(), Some("ally-escort".into())),
        );

        let mut bind_b = BTreeMap::new();
        bind_b.insert(
            (0, 4),
            ("strike:boss-warden".into(), Some("boss-warden".into())),
        );

        let mut inputs = BTreeMap::new();
        inputs.insert(
            "win-alpha".into(),
            WindowCombatTurnInput {
                pips: Some(&pips),
                hand: &hand_a,
                player: &player,
                enemies: &enemies_a,
                allies: &allies_a,
                friendly_slots: &[2],
                action_binding: bind_a,
                outcome_distributions: BTreeMap::new(),
            },
        );
        inputs.insert(
            "win-beta".into(),
            WindowCombatTurnInput {
                pips: Some(&pips),
                hand: &hand_b,
                player: &player,
                enemies: &enemies_b,
                allies: &allies_b,
                friendly_slots: &[],
                action_binding: bind_b,
                outcome_distributions: BTreeMap::new(),
            },
        );

        // Round 1 staggered deadlines: win-beta (1400) before win-alpha (1700).
        arbiter
            .set_turn_deadline("win-alpha", 1000, ReplayProviderMode::PixelsOnly, 1700)
            .expect("dl a1");
        arbiter
            .set_turn_deadline("win-beta", 1000, ReplayProviderMode::PixelsOnly, 1400)
            .expect("dl b1");

        // Turn 1: win-beta acts, win-alpha remains untouched (0 dispatches).
        let s1 = eval
            .execute_next_arbiter_combat_turn(
                &mut arbiter,
                &inputs,
                1050,
                ReplayProviderMode::PixelsOnly,
            )
            .expect("step 1")
            .expect("slot 1");
        assert_eq!(s1.observed_window_count, 2);
        assert_eq!(s1.selected_slot.window_id, "win-beta");
        assert!(
            !s1.switch_receipt
                .as_ref()
                .expect("switch 1")
                .physical_window_activated
        );
        assert_eq!(s1.dispatch_receipt.receipt.action_id, "strike:boss-warden");
        assert!(!s1.dispatch_receipt.receipt.physical_input_dispatched);
        assert!(matches!(
            s1.score.consequence,
            ConsequenceSource::ObservedFilmedCast { .. }
        ));
        assert_eq!(arbiter.snapshot().dispatches_per_window["win-beta"], 1);
        assert_eq!(arbiter.snapshot().dispatches_per_window["win-alpha"], 0);

        // Turn 2: win-alpha acts (AoE vetoed, Mend elevated on wounded escort), win-beta stays at 1.
        let s2 = eval
            .execute_next_arbiter_combat_turn(
                &mut arbiter,
                &inputs,
                1100,
                ReplayProviderMode::PixelsOnly,
            )
            .expect("step 2")
            .expect("slot 2");
        assert_eq!(s2.selected_slot.window_id, "win-alpha");
        assert_eq!(s2.dispatch_receipt.receipt.action_id, "mend:ally-escort");
        assert!(s2.score.matched_filmed_action && s2.score.matched_filmed_target);
        assert_eq!(arbiter.snapshot().dispatches_per_window["win-alpha"], 1);
        assert_eq!(arbiter.snapshot().dispatches_per_window["win-beta"], 1);

        // Round 2 staggered deadlines: win-alpha (2400) before win-beta (2800).
        // Notice win-alpha is ALREADY focused, so no extra window switch occurs!
        arbiter
            .set_turn_deadline("win-alpha", 2000, ReplayProviderMode::PixelsOnly, 2400)
            .expect("dl a2");
        arbiter
            .set_turn_deadline("win-beta", 2000, ReplayProviderMode::PixelsOnly, 2800)
            .expect("dl b2");

        // Turn 3: win-alpha acts on Round 2 (escort now 900/1000 HP -> Strike boss-sentinel; AoE still vetoed).
        let s3 = eval
            .execute_next_arbiter_combat_turn(
                &mut arbiter,
                &inputs,
                2050,
                ReplayProviderMode::PixelsOnly,
            )
            .expect("step 3")
            .expect("slot 3");
        assert_eq!(s3.selected_slot.window_id, "win-alpha");
        assert!(
            s3.switch_receipt.is_none(),
            "already focused window should not churn focus"
        );
        assert_eq!(
            s3.dispatch_receipt.receipt.action_id,
            "strike:boss-sentinel"
        );
        assert!(s3.score.matched_filmed_action && s3.score.matched_filmed_target);
        assert_eq!(arbiter.snapshot().dispatches_per_window["win-alpha"], 2);
        assert_eq!(arbiter.snapshot().dispatches_per_window["win-beta"], 1);

        // Turn 4: win-beta acts on Round 2; win-alpha stays at 2.
        let s4 = eval
            .execute_next_arbiter_combat_turn(
                &mut arbiter,
                &inputs,
                2100,
                ReplayProviderMode::PixelsOnly,
            )
            .expect("step 4")
            .expect("slot 4");
        assert_eq!(s4.selected_slot.window_id, "win-beta");
        assert!(s4.switch_receipt.is_some());
        assert_eq!(s4.dispatch_receipt.receipt.action_id, "strike:boss-warden");
        assert!(s4.score.matched_filmed_action && s4.score.matched_filmed_target);

        // No pending turns left -> Ok(None), total 4 dispatches (2 per fight).
        assert_eq!(
            eval.execute_next_arbiter_combat_turn(
                &mut arbiter,
                &inputs,
                2150,
                ReplayProviderMode::PixelsOnly
            )
            .expect("done"),
            None
        );
        let snap = arbiter.snapshot();
        assert_eq!(snap.total_dispatches, 4);
        assert_eq!(snap.dispatches_per_window["win-alpha"], 2);
        assert_eq!(snap.dispatches_per_window["win-beta"], 2);
    }

    /// One recorded window `win-neg` (encounter `enc-neg`, revision 1, legal `strike:boss`) with a
    /// turn deadline of 1500 ms, shared by the arbiter driver's negative tests.
    fn single_window_neg_arbiter() -> MultiWindowEncounterArbiter {
        use maelstrom_core::recording_env::{
            ClockAlignment, FieldProvenance, LegalActionCandidate, NeutralRecordedObservation,
            ObservationBinding, RecordedAssetKind, RecordedAssetRef, RecordedEncounterProvider,
            RecordedFrameRecord, RecordingManifest, ReplayModalityMask, ReplayNamespace,
            ViewportMetadata,
        };

        let digest: String = core::iter::repeat('c').take(64).collect();
        let ns = ReplayNamespace::new("sess-neg").expect("ns");
        let binding = ObservationBinding {
            target_session_id: "sess-neg".into(),
            target_window_id: "win-neg".into(),
            encounter_id: "enc-neg".into(),
            actor_id: "wizard-self".into(),
            round: Some(1),
            revision: 1,
            card_instance_id: None,
        };
        let clock = ClockAlignment {
            source_clock_ms: 1000,
            virtual_time_ms: 1000,
            uncertainty_ms: 4,
            gap_ms: 0,
        };
        let obs = NeutralRecordedObservation {
            replay_namespace: ns,
            binding: binding.clone(),
            clock,
            modalities: ReplayModalityMask::default(),
            in_combat: Some(true),
            entities: Vec::new(),
            party_vitals: Vec::new(),
            ordered_interrupts: Vec::new(),
            mitigation_expiries: Vec::new(),
            legal_action_candidates: vec![LegalActionCandidate {
                action_id: "strike:boss".into(),
                label: "Strike".into(),
                card_instance_id: None,
                target_actor_id: Some("boss".into()),
                legal: true,
                provenance: FieldProvenance::observed("adapter", 0, 1.0),
            }],
            ui_tree_nodes: Vec::new(),
            events: Vec::new(),
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: BTreeMap::new(),
        };
        let mut hashes = BTreeMap::new();
        hashes.insert("png-0".into(), digest.clone());
        let provider = RecordedEncounterProvider::import(
            RecordingManifest {
                schema_version: 1,
                session_id: "sess-neg".into(),
                target_window_id: "win-neg".into(),
                game_id: "wizard101".into(),
                viewport: ViewportMetadata {
                    width: 1280,
                    height: 720,
                    dpi: 96,
                    build_id: "neg".into(),
                    schema_version: 1,
                },
                assets: vec![RecordedAssetRef {
                    asset_id: "png-0".into(),
                    relative_path: "frames/0.png".into(),
                    sha256: digest,
                    kind: RecordedAssetKind::VideoChunk,
                    byte_len: 128,
                }],
                frames: vec![RecordedFrameRecord {
                    frame_id: "f-0".into(),
                    clock,
                    binding,
                    asset_ids: vec!["png-0".into()],
                    pixel_observation: Some(obs),
                    ui_tree_observation: None,
                    telemetry_observation: None,
                    raw_unknown_fields: BTreeMap::new(),
                    scorer_truth: None,
                }],
            },
            &hashes,
        )
        .expect("import");

        let mut arbiter = MultiWindowEncounterArbiter::new();
        arbiter.register_window(provider).expect("reg");
        arbiter
            .set_turn_deadline("win-neg", 1000, ReplayProviderMode::PixelsOnly, 1500)
            .expect("deadline");
        arbiter
    }

    #[test]
    fn multi_window_arbiter_combat_driver_fails_closed_on_missing_binding_or_expired_deadline() {
        let mut arbiter = single_window_neg_arbiter();

        let eval = CombatTurnEvaluator::new(MagicSchool::Fire, 1.0);
        let pips = CombatPips::new(2, 2, 0);
        let mut player = CombatantState::new(0, "wizard-self", MagicSchool::Fire, 2000.0);
        player.max_health = 2000.0;
        let mut boss = CombatantState::new(4, "boss", MagicSchool::Ice, 800.0);
        boss.max_health = 800.0;
        let enemies = [boss];
        let mut strike = CombatCardCandidate::new(
            0,
            "Strike",
            MagicSchool::Fire,
            3,
            SpellCardType::DamageSingle,
        );
        strike.base_damage = 500.0;
        strike.accuracy = 0.95;
        let hand = [strike];

        // 1. Empty action_binding -> fails closed with IllegalAction, zero dispatches.
        let mut unmapped_inputs = BTreeMap::new();
        unmapped_inputs.insert(
            "win-neg".into(),
            WindowCombatTurnInput {
                pips: Some(&pips),
                hand: &hand,
                player: &player,
                enemies: &enemies,
                allies: &[],
                friendly_slots: &[],
                action_binding: BTreeMap::new(),
                outcome_distributions: BTreeMap::new(),
            },
        );
        assert!(matches!(
            eval.execute_next_arbiter_combat_turn(
                &mut arbiter,
                &unmapped_inputs,
                1100,
                ReplayProviderMode::PixelsOnly
            ),
            Err(RecordingEnvError::IllegalAction { .. })
        ));
        assert_eq!(arbiter.snapshot().total_dispatches, 0);

        // 2. Expired deadline -> fails closed with DecisionDeadlineExpired, zero dispatches.
        assert!(matches!(
            eval.execute_next_arbiter_combat_turn(
                &mut arbiter,
                &unmapped_inputs,
                1501,
                ReplayProviderMode::PixelsOnly
            ),
            Err(RecordingEnvError::DecisionDeadlineExpired { .. })
        ));
        assert_eq!(arbiter.snapshot().total_dispatches, 0);
    }

    /// A Pass the evaluator ranks first must not be replaced by the next mapped card.
    /// The only card here is a weak, unlikely strike that scores below Pass. Without the
    /// check the driver skipped the unmapped Pass and dispatched `strike:boss` anyway.
    #[test]
    fn multi_window_arbiter_combat_driver_honours_a_top_ranked_pass() {
        let eval = CombatTurnEvaluator::new(MagicSchool::Fire, 1.0);
        let pips = CombatPips::new(4, 0, 0);
        let mut player = CombatantState::new(0, "wizard-self", MagicSchool::Fire, 2000.0);
        player.max_health = 2000.0;
        let mut boss = CombatantState::new(4, "boss", MagicSchool::Ice, 800.0);
        boss.max_health = 800.0;
        let enemies = [boss];
        let mut strike = CombatCardCandidate::new(
            0,
            "Strike",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        );
        strike.base_damage = 0.1;
        strike.accuracy = 0.05;
        let hand = [strike];
        let ranked = eval
            .evaluate_encounter_options(
                Some(&pips),
                &hand,
                &player,
                &enemies,
                &[],
                &[],
                &EncounterTriageContext {
                    ordered_interrupts: &[],
                    mitigation_expiries: &[],
                    party_vitals: &[],
                    outcome_distributions: &BTreeMap::new(),
                },
            )
            .expect("ranked");
        assert!(
            matches!(ranked[0].decision, CombatDecision::Pass { .. }),
            "fixture must rank Pass first: {:?}",
            ranked[0].decision
        );

        let mut arbiter = single_window_neg_arbiter();
        let mut binding = BTreeMap::new();
        binding.insert(
            (0usize, 4usize),
            (String::from("strike:boss"), Some(String::from("boss"))),
        );
        let mut inputs = BTreeMap::new();
        inputs.insert(
            String::from("win-neg"),
            WindowCombatTurnInput {
                pips: Some(&pips),
                hand: &hand,
                player: &player,
                enemies: &enemies,
                allies: &[],
                friendly_slots: &[],
                action_binding: binding,
                outcome_distributions: BTreeMap::new(),
            },
        );
        let result = eval.execute_next_arbiter_combat_turn(
            &mut arbiter,
            &inputs,
            1100,
            ReplayProviderMode::PixelsOnly,
        );
        assert!(
            matches!(&result, Err(RecordingEnvError::IllegalAction { action_id }) if action_id == "evaluator-chose-pass"),
            "{result:?}"
        );
        assert_eq!(arbiter.snapshot().total_dispatches, 0);
    }
}
