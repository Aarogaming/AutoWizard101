//! `pet_and_cantrip_arbiter`: Pet Will-Cast and Field Cantrip Ability Arbiter.
//!
//! Governs autonomous activation of combat Pet Will-Cast abilities (emergency healing,
//! attack-buff stacking, and finishing burst) without consuming player turn authority,
//! and evaluates field magic cantrips for solo and multi-lock magic chest interaction.
//!
//! ### Provenance & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Turn Independence: Pet Will-Cast does not consume the player's primary combat action;
//!    both pet will-cast and a player spell can be dispatched in the same turn.
//! 2. Morale & Cooldown Safety: Prevents illegal pet cast spamming by tracking pet morale and
//!    turn cooldowns strictly.
//! 3. Proximity & Energy Gating: Cantrips are only evaluated within verified interaction range
//!    (<= 150.0 units) and when cantrip energy is sufficient, avoiding un-gated world dispatch.
//! 4. Multi-Lock Consensus: Three-lock chests strictly enforce required wizard consensus (>= 3).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.pet-and-cantrip-decide",
        inputs: &["round", "combatants", "planned-card"],
        outputs: &["will-cast-decision"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::InputEvent;

use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatantState, MagicSchool, SpellCardType,
};
pub use crate::minigame_domain::CantripChestType;

/// Active tactical talent possessed by an equipped combat pet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetWillCastTalent {
    pub name: String,
    pub school: MagicSchool,
    pub card_type: SpellCardType,
    pub base_damage: f64,
    pub heal_amount: f64,
    pub buff_percentage: f64,
    /// Minimum elapsed combat rounds between consecutive will-casts.
    pub cooldown_rounds: u32,
    /// Morale consumed from the pet on each activation.
    pub morale_cost: u32,
}

impl PetWillCastTalent {
    pub fn new(name: impl Into<String>, school: MagicSchool, card_type: SpellCardType) -> Self {
        Self {
            name: name.into(),
            school,
            card_type,
            base_damage: 0.0,
            heal_amount: 0.0,
            buff_percentage: 0.0,
            cooldown_rounds: 3,
            morale_cost: 10,
        }
    }

    pub fn with_damage(mut self, damage: f64) -> Self {
        self.base_damage = damage;
        self
    }

    pub fn with_heal(mut self, heal: f64) -> Self {
        self.heal_amount = heal;
        self
    }

    pub fn with_buff(mut self, buff: f64) -> Self {
        self.buff_percentage = buff;
        self
    }

    pub fn with_cooldown(mut self, rounds: u32) -> Self {
        self.cooldown_rounds = rounds;
        self
    }

    pub fn with_morale_cost(mut self, cost: u32) -> Self {
        self.morale_cost = cost;
        self
    }

    /// Converts this will-cast talent into a `CombatCardCandidate` with `is_pet_will_cast = true`.
    pub fn to_candidate_card(&self, slot_index: usize) -> CombatCardCandidate {
        let mut card = CombatCardCandidate::new(
            slot_index,
            format!("Pet:{}", self.name),
            self.school,
            0, // Pet will-casts do not cost player pips
            self.card_type,
        )
        .as_pet_will_cast();

        card.base_damage = self.base_damage;
        card.heal_amount = self.heal_amount;
        card.buff_percentage = self.buff_percentage;
        card
    }
}

/// Operational state of the player's equipped pet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetCombatState {
    pub equipped: bool,
    pub pet_name: String,
    pub current_morale: u32,
    pub max_morale: u32,
    pub will_cast_talent: Option<PetWillCastTalent>,
    pub last_cast_round: Option<u32>,
    pub total_will_casts: u32,
}

impl Default for PetCombatState {
    fn default() -> Self {
        Self {
            equipped: false,
            pet_name: String::new(),
            current_morale: 100,
            max_morale: 100,
            will_cast_talent: None,
            last_cast_round: None,
            total_will_casts: 0,
        }
    }
}

impl PetCombatState {
    pub fn new(name: impl Into<String>, max_morale: u32) -> Self {
        Self {
            equipped: true,
            pet_name: name.into(),
            current_morale: max_morale,
            max_morale,
            will_cast_talent: None,
            last_cast_round: None,
            total_will_casts: 0,
        }
    }

    pub fn with_talent(mut self, talent: PetWillCastTalent) -> Self {
        self.will_cast_talent = Some(talent);
        self
    }

    /// Pre-configured starter pet with damage blade will-cast talent.
    pub fn starter_blade_pet(school: MagicSchool) -> Self {
        let talent = PetWillCastTalent::new(
            format!("{:?} Blade", school),
            school,
            SpellCardType::BladeSelf,
        )
        .with_buff(0.35)
        .with_cooldown(3)
        .with_morale_cost(10);

        Self::new("Sparky", 100).with_talent(talent)
    }

    /// Pre-configured starter pet with emergency sprite heal will-cast talent.
    pub fn starter_sprite_pet() -> Self {
        let talent = PetWillCastTalent::new("Sprite", MagicSchool::Life, SpellCardType::HealSelf)
            .with_heal(240.0)
            .with_cooldown(2)
            .with_morale_cost(10);

        Self::new("Daisy", 100).with_talent(talent)
    }

    /// Verifies whether the pet is currently capable of executing its will-cast talent.
    pub fn can_will_cast(&self, current_round: u32) -> bool {
        if !self.equipped {
            return false;
        }
        let talent = match self.will_cast_talent.as_ref() {
            Some(t) => t,
            None => return false,
        };

        if self.current_morale < talent.morale_cost {
            return false;
        }

        if let Some(last) = self.last_cast_round {
            if current_round < last + talent.cooldown_rounds {
                return false;
            }
        }

        true
    }

    /// Records execution of a will-cast talent, deducting morale and updating cooldown round.
    pub fn record_will_cast(&mut self, current_round: u32) -> Result<(), &'static str> {
        let talent = self
            .will_cast_talent
            .as_ref()
            .ok_or("No will-cast talent equipped on pet")?;

        if self.current_morale < talent.morale_cost {
            return Err("Insufficient pet morale for will-cast");
        }

        self.current_morale = self.current_morale.saturating_sub(talent.morale_cost);
        self.last_cast_round = Some(current_round);
        self.total_will_casts += 1;
        Ok(())
    }

    pub fn replenish_morale(&mut self, amount: u32) {
        self.current_morale = (self.current_morale + amount).min(self.max_morale);
    }
}

/// Decision outcome for pet will-cast evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PetWillCastDecision {
    /// Cast a buff blade/trap before the player's primary attack card lands.
    CastBuff {
        talent_name: String,
        buff_multiplier: f64,
    },
    /// Cast an emergency heal on the player.
    CastHeal {
        talent_name: String,
        heal_amount: f64,
    },
    /// Cast an extra burst damage strike on the target enemy.
    CastDamage {
        talent_name: String,
        estimated_damage: f64,
        target_index: usize,
    },
    /// No will-cast action triggered this round.
    Hold { reason: String },
}

/// Category of out-of-combat field magic cantrip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CantripCategory {
    /// Unlocking world magic chests.
    ChestUnlock,
    /// World traversal and utility (e.g. stealth, sprint).
    WorldUtility,
    /// Fast-travel portals and group recall.
    TeleportPortal,
    /// Aesthetic or celebration ritual buffs.
    RitualBuff,
}

/// Field cantrip spell specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CantripSpell {
    pub name: String,
    pub energy_cost: u32,
    pub tier: u8,
    pub category: CantripCategory,
}

impl CantripSpell {
    pub fn new(
        name: impl Into<String>,
        energy_cost: u32,
        tier: u8,
        category: CantripCategory,
    ) -> Self {
        Self {
            name: name.into(),
            energy_cost,
            tier,
            category,
        }
    }

    /// Standard Tier 1 chest unlocking cantrip: Magic Touch (costs 5 Cantrip Energy).
    pub fn magic_touch() -> Self {
        Self::new("Magic Touch", 5, 1, CantripCategory::ChestUnlock)
    }

    /// Tier 2 multi-lock chest cantrip: Second Chance (costs 10 Cantrip Energy).
    pub fn second_chance() -> Self {
        Self::new("Second Chance", 10, 2, CantripCategory::ChestUnlock)
    }

    /// Tier 2 world utility cantrip: Sneak Curse (costs 15 Cantrip Energy).
    pub fn sneak_curse() -> Self {
        Self::new("Sneak Curse", 15, 2, CantripCategory::WorldUtility)
    }

    /// Tier 3 ritual cantrip: Radiance (costs 20 Cantrip Energy).
    pub fn radiance() -> Self {
        Self::new("Radiance", 20, 3, CantripCategory::RitualBuff)
    }
}

/// Discrete energy resource pool governing cantrip spell dispatches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CantripEnergyPool {
    pub current_energy: u32,
    pub max_energy: u32,
    pub last_cast_time_ms: f64,
    pub total_cantrips_cast: u32,
}

impl Default for CantripEnergyPool {
    fn default() -> Self {
        Self::new(50)
    }
}

impl CantripEnergyPool {
    pub fn new(max_energy: u32) -> Self {
        Self {
            current_energy: max_energy,
            max_energy,
            last_cast_time_ms: 0.0,
            total_cantrips_cast: 0,
        }
    }

    pub fn can_cast(&self, cost: u32) -> bool {
        self.current_energy >= cost
    }

    pub fn consume_energy(&mut self, cost: u32, now_ms: f64) -> Result<(), &'static str> {
        if self.current_energy < cost {
            return Err("Insufficient cantrip energy");
        }
        self.current_energy -= cost;
        self.last_cast_time_ms = now_ms;
        self.total_cantrips_cast += 1;
        Ok(())
    }

    pub fn replenish(&mut self, amount: u32) {
        self.current_energy = (self.current_energy + amount).min(self.max_energy);
    }
}

/// Configuration settings for the Pet & Cantrip Arbiter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CantripArbiterConfig {
    /// Whether to automatically dispatch 'Magic Touch' when within range of a solo magic chest (default: true).
    pub auto_unlock_solo_chests: bool,
    /// Whether to attempt unlocking three-lock chests when sufficient players are present (default: false).
    pub auto_unlock_three_lock_chests: bool,
    /// Maximum 3D Euclidean distance allowed to initiate chest cantrip unlock (default: 150.0).
    pub max_chest_interaction_dist: f64,
    /// Minimum cantrip energy reserved as a safety buffer (default: 5).
    pub min_safe_cantrip_energy: u32,
    /// Key code emitted to toggle cantrips menu (default: 0x4A = 'J').
    pub cantrip_menu_key_code: u32,
}

impl Default for CantripArbiterConfig {
    fn default() -> Self {
        Self {
            auto_unlock_solo_chests: true,
            auto_unlock_three_lock_chests: false,
            max_chest_interaction_dist: 150.0,
            min_safe_cantrip_energy: 5,
            cantrip_menu_key_code: 0x4A,
        }
    }
}

/// Decision outcome for world cantrip interaction.
#[derive(Debug, Clone, PartialEq)]
pub enum CantripDispatchDecision {
    /// Actuate cantrip menu and cast unlocking spell on the chest.
    UnlockChest {
        chest_pos: (f64, f64, f64),
        cantrip: CantripSpell,
        events: Vec<InputEvent>,
    },
    /// Cantrip rejected due to depleted cantrip energy.
    BlockedInsufficientEnergy { required: u32, available: u32 },
    /// Cantrip rejected because chest is outside interaction radius.
    BlockedDistance { distance: f64, max_allowed: f64 },
    /// Cantrip rejected because multi-lock chest requires more players.
    BlockedMultiLockMissingWizards { required: u32, present: u32 },
    /// Policy configured not to interact or no chest present.
    None,
}

/// Universal coordinator arbitrating pet will-cast combat triggers and world cantrip dispatches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetAndCantripArbiter {
    pub pet_state: PetCombatState,
    pub cantrip_pool: CantripEnergyPool,
    pub config: CantripArbiterConfig,
}

impl Default for PetAndCantripArbiter {
    fn default() -> Self {
        Self {
            pet_state: PetCombatState::default(),
            cantrip_pool: CantripEnergyPool::default(),
            config: CantripArbiterConfig::default(),
        }
    }
}

impl PetAndCantripArbiter {
    pub fn new(
        pet_state: PetCombatState,
        cantrip_pool: CantripEnergyPool,
        config: CantripArbiterConfig,
    ) -> Self {
        Self {
            pet_state,
            cantrip_pool,
            config,
        }
    }

    /// Evaluates combat state to recommend whether the pet should will-cast this turn.
    pub fn evaluate_pet_combat_turn(
        &mut self,
        current_round: u32,
        player: &CombatantState,
        enemies: &[CombatantState],
        planned_card_type: Option<SpellCardType>,
    ) -> PetWillCastDecision {
        if !self.pet_state.can_will_cast(current_round) {
            return PetWillCastDecision::Hold {
                reason: "Pet will-cast on cooldown or insufficient morale".to_string(),
            };
        }

        let talent = match self.pet_state.will_cast_talent.clone() {
            Some(t) => t,
            None => {
                return PetWillCastDecision::Hold {
                    reason: "No will-cast talent equipped".to_string(),
                }
            }
        };

        // 1. Emergency Heal Synergy: Player health <= 40% and talent is Heal
        let health_ratio = if player.max_health > 0.0 {
            player.current_health / player.max_health
        } else {
            1.0
        };

        if health_ratio <= 0.40 && talent.card_type == SpellCardType::HealSelf {
            let _ = self.pet_state.record_will_cast(current_round);
            return PetWillCastDecision::CastHeal {
                talent_name: talent.name.clone(),
                heal_amount: talent.heal_amount,
            };
        }

        // 2. Attack Stacking Synergy: Player is planning an attack and pet has a Blade
        if let Some(card_type) = planned_card_type {
            if (card_type == SpellCardType::DamageSingle || card_type == SpellCardType::DamageAoE)
                && talent.card_type == SpellCardType::BladeSelf
            {
                let _ = self.pet_state.record_will_cast(current_round);
                return PetWillCastDecision::CastBuff {
                    talent_name: talent.name.clone(),
                    buff_multiplier: talent.buff_percentage,
                };
            }
        }

        // 3. Direct Damage Finisher: If enemy has low health and pet damage is significant
        if talent.card_type == SpellCardType::DamageSingle && talent.base_damage > 0.0 {
            if let Some(enemy) = enemies.iter().find(|e| {
                e.is_alive && e.current_health > 0.0 && e.current_health <= talent.base_damage * 1.5
            }) {
                let _ = self.pet_state.record_will_cast(current_round);
                return PetWillCastDecision::CastDamage {
                    talent_name: talent.name.clone(),
                    estimated_damage: talent.base_damage,
                    target_index: enemy.pedestal_index,
                };
            }
        }

        PetWillCastDecision::Hold {
            reason: "No immediate tactical synergy for pet will-cast".to_string(),
        }
    }

    /// Evaluates nearby magic chest observations and arbitrates cantrip unlocking dispatch.
    pub fn evaluate_chest_cantrip(
        &mut self,
        player_pos: (f64, f64, f64),
        chest_pos: (f64, f64, f64),
        chest_type: &CantripChestType,
        nearby_wizards: u32,
        now_ms: f64,
    ) -> CantripDispatchDecision {
        let dx = chest_pos.0 - player_pos.0;
        let dy = chest_pos.1 - player_pos.1;
        let dz = chest_pos.2 - player_pos.2;
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();

        // 1. Proximity Check
        if distance > self.config.max_chest_interaction_dist {
            return CantripDispatchDecision::BlockedDistance {
                distance,
                max_allowed: self.config.max_chest_interaction_dist,
            };
        }

        // 2. Chest Archetype and Wizard Consensus Check
        let (cantrip, req_wizards) = match chest_type {
            CantripChestType::Solo => {
                if !self.config.auto_unlock_solo_chests {
                    return CantripDispatchDecision::None;
                }
                (CantripSpell::magic_touch(), 1)
            }
            CantripChestType::ThreeLock { required_wizards } => {
                if !self.config.auto_unlock_three_lock_chests {
                    return CantripDispatchDecision::None;
                }
                (CantripSpell::second_chance(), *required_wizards as u32)
            }
        };

        if nearby_wizards < req_wizards {
            return CantripDispatchDecision::BlockedMultiLockMissingWizards {
                required: req_wizards,
                present: nearby_wizards,
            };
        }

        // 3. Cantrip Energy Check
        if !self.cantrip_pool.can_cast(cantrip.energy_cost) {
            return CantripDispatchDecision::BlockedInsufficientEnergy {
                required: cantrip.energy_cost,
                available: self.cantrip_pool.current_energy,
            };
        }

        // 4. Consume Energy and Emit Keypress Actuation Sequence
        let _ = self
            .cantrip_pool
            .consume_energy(cantrip.energy_cost, now_ms);
        let key = self.config.cantrip_menu_key_code;

        let events = vec![
            InputEvent::KeyDown { key_code: key },
            InputEvent::Sleep { duration_ms: 100 },
            InputEvent::KeyUp { key_code: key },
            InputEvent::Sleep { duration_ms: 250 },
            // Hotkey 1 to cast selected slot
            InputEvent::KeyDown { key_code: 0x31 },
            InputEvent::Sleep { duration_ms: 100 },
            InputEvent::KeyUp { key_code: 0x31 },
        ];

        CantripDispatchDecision::UnlockChest {
            chest_pos,
            cantrip,
            events,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pet_combat_state_cooldown_and_morale() {
        let mut pet = PetCombatState::starter_blade_pet(MagicSchool::Fire);
        assert!(pet.can_will_cast(1));
        assert_eq!(pet.current_morale, 100);

        // Record cast at round 1 -> costs 10 morale, cooldown is 3 rounds
        assert!(pet.record_will_cast(1).is_ok());
        assert_eq!(pet.current_morale, 90);
        assert_eq!(pet.total_will_casts, 1);
        assert_eq!(pet.last_cast_round, Some(1));

        // Round 2 and 3 should be on cooldown (1 + 3 = round 4 ready)
        assert!(!pet.can_will_cast(2));
        assert!(!pet.can_will_cast(3));
        assert!(pet.can_will_cast(4));

        // Depleting morale blocks casting
        pet.current_morale = 5;
        assert!(!pet.can_will_cast(4));

        // Replenish morale allows casting again
        pet.replenish_morale(10);
        assert_eq!(pet.current_morale, 15);
        assert!(pet.can_will_cast(4));
    }

    #[test]
    fn test_pet_will_cast_attack_buff_synergy() {
        let mut arbiter = PetAndCantripArbiter::default();
        arbiter.pet_state = PetCombatState::starter_blade_pet(MagicSchool::Fire);

        let player = CombatantState::new(7, "Hero", MagicSchool::Fire, 500.0);
        let enemies = vec![CombatantState::new(0, "Mob", MagicSchool::Ice, 300.0)];

        // When player plans DamageSingle attack, pet evaluates and triggers CastBuff
        let decision = arbiter.evaluate_pet_combat_turn(
            1,
            &player,
            &enemies,
            Some(SpellCardType::DamageSingle),
        );

        match decision {
            PetWillCastDecision::CastBuff {
                talent_name,
                buff_multiplier,
            } => {
                assert!(talent_name.contains("Blade"));
                assert!((buff_multiplier - 0.35).abs() < 1e-4);
            }
            other => panic!("Expected CastBuff, got {:?}", other),
        }
    }

    #[test]
    fn test_pet_will_cast_emergency_heal_synergy() {
        let mut arbiter = PetAndCantripArbiter::default();
        arbiter.pet_state = PetCombatState::starter_sprite_pet();

        // Player health is 100 / 500 (20% <= 40%)
        let mut player = CombatantState::new(7, "Hero", MagicSchool::Life, 500.0);
        player.current_health = 100.0;
        let enemies = vec![CombatantState::new(0, "Mob", MagicSchool::Death, 400.0)];

        let decision = arbiter.evaluate_pet_combat_turn(1, &player, &enemies, None);

        match decision {
            PetWillCastDecision::CastHeal {
                talent_name,
                heal_amount,
            } => {
                assert_eq!(talent_name, "Sprite");
                assert_eq!(heal_amount, 240.0);
            }
            other => panic!("Expected CastHeal, got {:?}", other),
        }
    }

    #[test]
    fn test_cantrip_solo_chest_unlock_success() {
        let mut arbiter = PetAndCantripArbiter::default();
        let player_pos = (100.0, 100.0, 0.0);
        let chest_pos = (120.0, 120.0, 0.0); // Distance ~28.28 units <= 150.0

        let decision = arbiter.evaluate_chest_cantrip(
            player_pos,
            chest_pos,
            &CantripChestType::Solo,
            1,
            1000.0,
        );

        match decision {
            CantripDispatchDecision::UnlockChest {
                cantrip, events, ..
            } => {
                assert_eq!(cantrip.name, "Magic Touch");
                assert_eq!(cantrip.energy_cost, 5);
                assert_eq!(arbiter.cantrip_pool.current_energy, 45); // 50 - 5
                assert_eq!(arbiter.cantrip_pool.total_cantrips_cast, 1);
                assert!(!events.is_empty());
            }
            other => panic!("Expected UnlockChest, got {:?}", other),
        }
    }

    #[test]
    fn test_cantrip_chest_blocked_distance_and_energy() {
        let mut arbiter = PetAndCantripArbiter::default();
        let player_pos = (0.0, 0.0, 0.0);
        let far_chest_pos = (200.0, 200.0, 0.0); // Distance ~282.8 > 150.0

        // Distance check failure
        let d1 = arbiter.evaluate_chest_cantrip(
            player_pos,
            far_chest_pos,
            &CantripChestType::Solo,
            1,
            1000.0,
        );
        assert!(matches!(
            d1,
            CantripDispatchDecision::BlockedDistance { .. }
        ));

        // Energy check failure
        let close_chest_pos = (50.0, 0.0, 0.0);
        arbiter.cantrip_pool.current_energy = 2; // < 5 required
        let d2 = arbiter.evaluate_chest_cantrip(
            player_pos,
            close_chest_pos,
            &CantripChestType::Solo,
            1,
            2000.0,
        );
        assert!(matches!(
            d2,
            CantripDispatchDecision::BlockedInsufficientEnergy { .. }
        ));
    }

    #[test]
    fn test_cantrip_multi_lock_consensus_enforcement() {
        let mut arbiter = PetAndCantripArbiter::default();
        arbiter.config.auto_unlock_three_lock_chests = true;
        let player_pos = (0.0, 0.0, 0.0);
        let chest_pos = (50.0, 0.0, 0.0);

        // With only 1 wizard present, 3-lock chest is blocked
        let d1 = arbiter.evaluate_chest_cantrip(
            player_pos,
            chest_pos,
            &CantripChestType::ThreeLock {
                required_wizards: 3,
            },
            1,
            1000.0,
        );
        assert!(matches!(
            d1,
            CantripDispatchDecision::BlockedMultiLockMissingWizards {
                required: 3,
                present: 1
            }
        ));

        // With 3 wizards present, unlocks with Second Chance (cost 10)
        let d2 = arbiter.evaluate_chest_cantrip(
            player_pos,
            chest_pos,
            &CantripChestType::ThreeLock {
                required_wizards: 3,
            },
            3,
            2000.0,
        );
        match d2 {
            CantripDispatchDecision::UnlockChest { cantrip, .. } => {
                assert_eq!(cantrip.name, "Second Chance");
                assert_eq!(cantrip.energy_cost, 10);
                assert_eq!(arbiter.cantrip_pool.current_energy, 40);
            }
            other => panic!("Expected UnlockChest, got {:?}", other),
        }
    }
}
