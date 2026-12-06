//! `treasure_card_quiver`: Automated Sideboard & Treasure Card (TC) Quiver Dispatcher.
//!
//! Manages sideboard inventory, evaluates situational TC draw demands (emergency healing,
//! boss shield piercing, school prisms, and finishing strikes), selects optimal dead cards
//! for discard, and coordinates humanized discard-and-draw actuation.
//!
//! ### Provenance & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Facts != Authority != Actions: Sideboard inventory reflects observed or declared TC stock;
//!    drawing a card is an authorized decision step bounded by single-use tokens.
//! 2. Zero-Waste Conservation: Never discard a viable primary card or draw when hand already
//!    possesses a castable card answering the immediate combat demand.
//! 3. Hand Capacity Invariant: When hand is full (7 cards), discard is enforced before Draw.
//! 4. Fail-Safe Discard: Right-click on card center frees the hand slot without casting it.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.treasure-draw-demand",
        inputs: &["sideboard", "pips", "hand", "combatants"],
        outputs: &["draw-demand"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::kinematics::{FastPrng, Point2D};
use maelstrom_core::normalized_interaction::{InteractionError, NormalizedInteractionScaler};
use maelstrom_core::trajectory_streamer::TrajectoryStreamer;

use crate::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatantState, MagicSchool, SpellCardType,
};
use crate::normalized_combat_layout::CombatActuator;

/// Functional tactical category of a Treasure Card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TcCategory {
    /// Emergency healing when player health drops below safe threshold (e.g. Pixie, Satyr).
    EmergencyHeal,
    /// Shield or warding against lethal incoming damage (e.g. Tower Shield, Volcanic Shield).
    ShieldWard,
    /// Remove negative charms / weakness on self (e.g. Cleanse Charm).
    CleanseCharm,
    /// Remove or bypass shields on target enemy (e.g. Pierce, Steal Ward).
    PierceWard,
    /// Convert same-school damage against resistant bosses (e.g. Fire Prism).
    SchoolPrism,
    /// Heavy finishing burst damage when target is within TC lethal range (e.g. Sunbird, Kraken).
    FinishingDamage,
    /// Damage amplification blade or trap (e.g. Feint, Dragonblade, Elemental Blade).
    DamageBuff,
}

/// An individual Treasure Card held in the sideboard quiver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreasureCard {
    pub id: u32,
    pub name: String,
    pub school: MagicSchool,
    pub pip_cost: u32,
    pub card_type: SpellCardType,
    pub category: TcCategory,
    pub base_damage: f64,
    pub heal_amount: f64,
    pub buff_percentage: f64,
    pub accuracy: f64,
}

impl TreasureCard {
    pub fn new(
        id: u32,
        name: impl Into<String>,
        school: MagicSchool,
        pip_cost: u32,
        card_type: SpellCardType,
        category: TcCategory,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            school,
            pip_cost,
            card_type,
            category,
            base_damage: 0.0,
            heal_amount: 0.0,
            buff_percentage: 0.0,
            accuracy: 0.85,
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

    pub fn with_accuracy(mut self, accuracy: f64) -> Self {
        self.accuracy = accuracy;
        self
    }

    /// Converts this Treasure Card into a concrete `CombatCardCandidate` ready for hand simulation.
    pub fn to_candidate_card(&self, slot_index: usize) -> CombatCardCandidate {
        let mut card = CombatCardCandidate::new(
            slot_index,
            format!("TC:{}", self.name),
            self.school,
            self.pip_cost,
            self.card_type,
        );
        card.base_damage = self.base_damage;
        card.heal_amount = self.heal_amount;
        card.buff_percentage = self.buff_percentage;
        card
    }
}

/// Sideboard inventory quiver holding combat-ready Treasure Cards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SideboardQuiver {
    cards: Vec<TreasureCard>,
    max_capacity: usize,
    draw_count: u32,
}

impl Default for SideboardQuiver {
    fn default() -> Self {
        Self::new(30)
    }
}

impl SideboardQuiver {
    /// Creates a new `SideboardQuiver` with the given card capacity (default 30).
    pub fn new(max_capacity: usize) -> Self {
        Self {
            cards: Vec::new(),
            max_capacity,
            draw_count: 0,
        }
    }

    /// Pre-populates the quiver with a balanced Wizard City survival sideboard kit.
    pub fn with_starter_kit(school: MagicSchool) -> Self {
        let mut quiver = Self::new(30);

        // 2x TC Pixie (Emergency Healing)
        let _ = quiver.add_card(
            TreasureCard::new(
                1,
                "Pixie",
                MagicSchool::Life,
                2,
                SpellCardType::HealSelf,
                TcCategory::EmergencyHeal,
            )
            .with_heal(420.0)
            .with_accuracy(1.0),
        );
        let _ = quiver.add_card(
            TreasureCard::new(
                2,
                "Pixie",
                MagicSchool::Life,
                2,
                SpellCardType::HealSelf,
                TcCategory::EmergencyHeal,
            )
            .with_heal(420.0)
            .with_accuracy(1.0),
        );

        // 2x TC Tower Shield (Universal Ward)
        let _ = quiver.add_card(
            TreasureCard::new(
                3,
                "Tower Shield",
                MagicSchool::Ice,
                0,
                SpellCardType::ShieldSelf,
                TcCategory::ShieldWard,
            )
            .with_buff(-0.50)
            .with_accuracy(1.0),
        );
        let _ = quiver.add_card(
            TreasureCard::new(
                4,
                "Tower Shield",
                MagicSchool::Ice,
                0,
                SpellCardType::ShieldSelf,
                TcCategory::ShieldWard,
            )
            .with_buff(-0.50)
            .with_accuracy(1.0),
        );

        // 2x TC Feint (+70% Boss Burst Trap)
        let _ = quiver.add_card(
            TreasureCard::new(
                5,
                "Feint",
                MagicSchool::Death,
                1,
                SpellCardType::TrapEnemy,
                TcCategory::DamageBuff,
            )
            .with_buff(0.70)
            .with_accuracy(1.0),
        );
        let _ = quiver.add_card(
            TreasureCard::new(
                6,
                "Feint",
                MagicSchool::Death,
                1,
                SpellCardType::TrapEnemy,
                TcCategory::DamageBuff,
            )
            .with_buff(0.70)
            .with_accuracy(1.0),
        );

        // 1x TC Pierce (Ward Breaker)
        let _ = quiver.add_card(
            TreasureCard::new(
                7,
                "Pierce",
                MagicSchool::Myth,
                0,
                SpellCardType::TrapEnemy,
                TcCategory::PierceWard,
            )
            .with_accuracy(1.0),
        );

        // 1x TC Cleanse Charm (Weakness Removal)
        let _ = quiver.add_card(
            TreasureCard::new(
                8,
                "Cleanse Charm",
                MagicSchool::Storm,
                0,
                SpellCardType::BladeSelf,
                TcCategory::CleanseCharm,
            )
            .with_accuracy(1.0),
        );

        // 2x School Finishing Damage
        let (finisher_name, finisher_dmg, finisher_pips) = match school {
            MagicSchool::Fire => ("Sunbird", 345.0, 3),
            MagicSchool::Storm => ("Kraken", 560.0, 4),
            MagicSchool::Ice => ("Evil Snowman", 270.0, 3),
            MagicSchool::Myth => ("Humongofrog", 310.0, 4),
            MagicSchool::Life => ("Seraph", 375.0, 4),
            MagicSchool::Death => ("Vampire", 375.0, 4),
            MagicSchool::Balance => ("Locust Swarm", 285.0, 3),
            _ => ("Finisher Strike", 300.0, 3),
        };

        let _ = quiver.add_card(
            TreasureCard::new(
                9,
                finisher_name,
                school,
                finisher_pips,
                SpellCardType::DamageSingle,
                TcCategory::FinishingDamage,
            )
            .with_damage(finisher_dmg),
        );
        let _ = quiver.add_card(
            TreasureCard::new(
                10,
                finisher_name,
                school,
                finisher_pips,
                SpellCardType::DamageSingle,
                TcCategory::FinishingDamage,
            )
            .with_damage(finisher_dmg),
        );

        // 1x School Prism
        let prism_name = match school {
            MagicSchool::Fire => "Fire Prism",
            MagicSchool::Storm => "Storm Prism",
            MagicSchool::Ice => "Ice Prism",
            MagicSchool::Myth => "Myth Prism",
            MagicSchool::Life => "Life Prism",
            MagicSchool::Death => "Death Prism",
            MagicSchool::Balance => "Elemental Trap",
            _ => "Universal Prism",
        };
        let _ = quiver.add_card(
            TreasureCard::new(
                11,
                prism_name,
                school,
                0,
                SpellCardType::TrapEnemy,
                TcCategory::SchoolPrism,
            )
            .with_accuracy(1.0),
        );

        quiver
    }

    /// Adds a Treasure Card to the sideboard if capacity allows.
    pub fn add_card(&mut self, card: TreasureCard) -> Result<(), &'static str> {
        if self.cards.len() >= self.max_capacity {
            return Err("Sideboard quiver is at maximum capacity");
        }
        self.cards.push(card);
        Ok(())
    }

    /// Removes a specific card by its unique ID.
    pub fn remove_card(&mut self, id: u32) -> Option<TreasureCard> {
        if let Some(idx) = self.cards.iter().position(|c| c.id == id) {
            Some(self.cards.remove(idx))
        } else {
            None
        }
    }

    #[inline]
    pub fn total_cards(&self) -> usize {
        self.cards.len()
    }

    #[inline]
    pub fn max_capacity(&self) -> usize {
        self.max_capacity
    }

    #[inline]
    pub fn draw_count(&self) -> u32 {
        self.draw_count
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    #[inline]
    pub fn is_full(&self) -> bool {
        self.cards.len() >= self.max_capacity
    }

    #[inline]
    pub fn available_cards(&self) -> &[TreasureCard] {
        &self.cards
    }

    /// Returns all available cards belonging to the given functional category.
    pub fn cards_by_category(&self, category: TcCategory) -> Vec<&TreasureCard> {
        self.cards
            .iter()
            .filter(|c| c.category == category)
            .collect()
    }

    /// Counts available cards in a specific category.
    pub fn count_by_category(&self, category: TcCategory) -> usize {
        self.cards.iter().filter(|c| c.category == category).count()
    }

    /// Finds the best available card matching the demand and pip budget.
    pub fn find_best_for_demand(
        &self,
        category: TcCategory,
        available_pips: u32,
    ) -> Option<&TreasureCard> {
        let matching = self.cards_by_category(category);
        match category {
            TcCategory::EmergencyHeal => matching
                .into_iter()
                .filter(|c| c.pip_cost <= available_pips)
                .max_by(|a, b| a.heal_amount.total_cmp(&b.heal_amount)),
            TcCategory::FinishingDamage => matching
                .into_iter()
                .filter(|c| c.pip_cost <= available_pips)
                .max_by(|a, b| a.base_damage.total_cmp(&b.base_damage)),
            _ => matching.into_iter().find(|c| c.pip_cost <= available_pips),
        }
    }

    /// Draws and removes the best matching card from the sideboard quiver.
    pub fn draw_card_for_demand(
        &mut self,
        category: TcCategory,
        available_pips: u32,
    ) -> Option<TreasureCard> {
        let best_id = self.find_best_for_demand(category, available_pips)?.id;
        let card = self.remove_card(best_id)?;
        self.draw_count += 1;
        Some(card)
    }
}

/// Reason explaining why a Treasure Card draw was demanded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TcDemandReason {
    /// Player health ratio is below critical threshold and hand lacks healing.
    EmergencyHealNeeded {
        current_health: f64,
        max_health: f64,
        health_ratio: f64,
    },
    /// Primary enemy has heavy defensive ward blocking lethal progress.
    ShieldPierceNeeded { enemy_seat: usize },
    /// Primary enemy is same school as player and no prism is in hand.
    PrismNeeded { enemy_school: MagicSchool },
    /// Primary enemy is within lethal range of a finishing TC strike.
    FinishingLethalStrike {
        enemy_health: f64,
        estimated_tc_damage: f64,
    },
    /// Player has negative charm/weakness reducing damage output.
    CleanseCharmNeeded,
}

/// Tactical demand for a Treasure Card draw during combat turn planning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TcDrawDemand {
    pub category: TcCategory,
    pub reason: TcDemandReason,
    pub target_enemy_index: Option<usize>,
}

/// Configuration settings for the Treasure Card draw supervisor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TcDrawPolicyConfig {
    /// Health ratio below which emergency heal TC is demanded if hand lacks heal (default: 0.35).
    pub emergency_heal_threshold: f64,
    /// Whether to demand TC finishing strikes when lethal (default: true).
    pub enable_finishing_strikes: bool,
    /// Whether to demand TC shield pierce when boss has >= 50% ward (default: true).
    pub enable_shield_pierce: bool,
    /// Maximum cards allowed in hand before forcing a discard to draw TC (default: 7).
    pub max_hand_size: usize,
    /// Pip margin required to cast a finishing TC (default: 0).
    pub min_pips_for_finisher: u32,
}

impl Default for TcDrawPolicyConfig {
    fn default() -> Self {
        Self {
            emergency_heal_threshold: 0.35,
            enable_finishing_strikes: true,
            enable_shield_pierce: true,
            max_hand_size: 7,
            min_pips_for_finisher: 0,
        }
    }
}

/// Selects the optimal card in hand to discard when making room for a Treasure Card draw.
pub struct DiscardSelector;

impl DiscardSelector {
    /// Classifies cards in hand to select the lowest-value "dead card" to discard.
    ///
    /// Never discards single copies of heals when health is depressed (< 0.60).
    /// Prioritizes:
    /// 1. High-pip uncastable spells (pip_cost >= available_pips + 4).
    /// 2. Redundant duplicate buff cards (blades/traps).
    /// 3. Lowest damage per pip cards.
    /// 4. Fallback: last slot in hand.
    pub fn select_discard_slot(
        hand: &[CombatCardCandidate],
        available_pips: u32,
        health_ratio: f64,
    ) -> Option<usize> {
        if hand.is_empty() {
            return None;
        }

        // Criterion 1: High-pip uncastable cards (cannot cast anytime soon)
        if let Some(card) = hand
            .iter()
            .filter(|c| {
                if health_ratio < 0.60 && c.card_type == SpellCardType::HealSelf {
                    return false;
                }
                c.pip_cost >= available_pips + 4
            })
            .max_by_key(|c| c.pip_cost)
        {
            return Some(card.slot_index);
        }

        // Criterion 2: Redundant duplicate buff cards
        for (i, c1) in hand.iter().enumerate() {
            if c1.card_type == SpellCardType::BladeSelf || c1.card_type == SpellCardType::TrapEnemy
            {
                for c2 in hand.iter().skip(i + 1) {
                    if c1.name == c2.name {
                        return Some(c2.slot_index);
                    }
                }
            }
        }

        // Criterion 3: Lowest damage-per-pip card
        let non_heals: Vec<&CombatCardCandidate> = hand
            .iter()
            .filter(|c| {
                if health_ratio < 0.60 && c.card_type == SpellCardType::HealSelf {
                    false
                } else {
                    true
                }
            })
            .collect();

        if let Some(card) = non_heals.into_iter().min_by(|a, b| {
            let dpp_a = if a.pip_cost > 0 {
                a.base_damage / a.pip_cost as f64
            } else {
                a.base_damage
            };
            let dpp_b = if b.pip_cost > 0 {
                b.base_damage / b.pip_cost as f64
            } else {
                b.base_damage
            };
            dpp_a.total_cmp(&dpp_b)
        }) {
            return Some(card.slot_index);
        }

        // Fallback: discard last card in hand
        hand.last().map(|c| c.slot_index)
    }
}

/// Evaluator analyzing combat state to determine if a Treasure Card draw is tactically demanded.
pub struct TcDrawEvaluator;

impl TcDrawEvaluator {
    /// Evaluates combat observations against the policy config and sideboard quiver stock.
    pub fn evaluate_demand(
        config: &TcDrawPolicyConfig,
        quiver: &SideboardQuiver,
        pips: &CombatPips,
        hand: &[CombatCardCandidate],
        player: &CombatantState,
        enemies: &[CombatantState],
        gear_multiplier: f64,
    ) -> Option<TcDrawDemand> {
        let total_pips = pips
            .regular_pips
            .saturating_add(pips.power_pips.saturating_mul(2));
        let health_ratio = if player.max_health > 0.0 {
            player.current_health / player.max_health
        } else {
            1.0
        };

        // 1. Priority 1: Emergency Healing Check
        if health_ratio <= config.emergency_heal_threshold {
            let has_castable_heal = hand
                .iter()
                .any(|c| c.card_type == SpellCardType::HealSelf && c.pip_cost <= total_pips);

            if !has_castable_heal {
                if quiver
                    .find_best_for_demand(TcCategory::EmergencyHeal, total_pips)
                    .is_some()
                {
                    return Some(TcDrawDemand {
                        category: TcCategory::EmergencyHeal,
                        reason: TcDemandReason::EmergencyHealNeeded {
                            current_health: player.current_health,
                            max_health: player.max_health,
                            health_ratio,
                        },
                        target_enemy_index: None,
                    });
                }
            }
        }

        // Find primary live enemy
        let primary_enemy = enemies
            .iter()
            .find(|e| e.is_alive && e.current_health > 0.0);

        if let Some(enemy) = primary_enemy {
            // 2. Priority 2: School Prism Check
            if enemy.school == player.school {
                let has_prism_in_hand = hand.iter().any(|c| {
                    c.card_type == SpellCardType::TrapEnemy
                        && c.name.to_lowercase().contains("prism")
                });
                let enemy_has_prism = enemy.traps.iter().any(|&t| t < 0.0); // Prisms modeled as negative trap modifier

                if !has_prism_in_hand && !enemy_has_prism {
                    if quiver
                        .find_best_for_demand(TcCategory::SchoolPrism, total_pips)
                        .is_some()
                    {
                        return Some(TcDrawDemand {
                            category: TcCategory::SchoolPrism,
                            reason: TcDemandReason::PrismNeeded {
                                enemy_school: enemy.school,
                            },
                            target_enemy_index: Some(enemy.pedestal_index),
                        });
                    }
                }
            }

            // 3. Priority 3: Shield Pierce Check
            if config.enable_shield_pierce {
                let has_heavy_ward = enemy.wards.iter().any(|&w| w <= -0.50);
                let has_pierce_in_hand = hand
                    .iter()
                    .any(|c| c.name.to_lowercase().contains("pierce"));

                if has_heavy_ward && !has_pierce_in_hand {
                    if quiver
                        .find_best_for_demand(TcCategory::PierceWard, total_pips)
                        .is_some()
                    {
                        return Some(TcDrawDemand {
                            category: TcCategory::PierceWard,
                            reason: TcDemandReason::ShieldPierceNeeded {
                                enemy_seat: enemy.pedestal_index,
                            },
                            target_enemy_index: Some(enemy.pedestal_index),
                        });
                    }
                }
            }

            // 4. Priority 4: Finishing Lethal Strike Check
            if config.enable_finishing_strikes {
                // Check if main hand already has a lethal hit
                let hand_has_lethal = hand.iter().any(|c| {
                    if (c.card_type == SpellCardType::DamageSingle
                        || c.card_type == SpellCardType::DamageAoE)
                        && c.pip_cost <= total_pips
                    {
                        c.base_damage * gear_multiplier >= enemy.current_health
                    } else {
                        false
                    }
                });

                if !hand_has_lethal {
                    if let Some(tc) =
                        quiver.find_best_for_demand(TcCategory::FinishingDamage, total_pips)
                    {
                        let estimated_tc_dmg = tc.base_damage * gear_multiplier;
                        if estimated_tc_dmg >= enemy.current_health {
                            return Some(TcDrawDemand {
                                category: TcCategory::FinishingDamage,
                                reason: TcDemandReason::FinishingLethalStrike {
                                    enemy_health: enemy.current_health,
                                    estimated_tc_damage: estimated_tc_dmg,
                                },
                                target_enemy_index: Some(enemy.pedestal_index),
                            });
                        }
                    }
                }
            }
        }

        None
    }
}

/// Concrete execution plan for performing a discard-and-draw TC sequence.
pub struct TcDrawPlan {
    pub discard_slot: Option<usize>,
    pub target_tc: TreasureCard,
    pub discard_streamer: Option<TrajectoryStreamer>,
    pub draw_streamer: TrajectoryStreamer,
}

impl TcDrawPlan {
    /// Plans and instantiates trajectory streamers for the discard (if needed) and Draw TC button click.
    pub fn plan_execution(
        demand: &TcDrawDemand,
        quiver: &mut SideboardQuiver,
        hand: &[CombatCardCandidate],
        pips: &CombatPips,
        player_health_ratio: f64,
        max_hand_size: usize,
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<Self, InteractionError> {
        let total_pips = pips
            .regular_pips
            .saturating_add(pips.power_pips.saturating_mul(2));
        let target_tc = quiver
            .draw_card_for_demand(demand.category, total_pips)
            .ok_or_else(|| {
                InteractionError::KinematicsFailure(
                    "Demanded TC is no longer available in quiver".to_string(),
                )
            })?;

        // Determine if discard is required (hand is full or at max capacity)
        let discard_slot = if hand.len() >= max_hand_size {
            DiscardSelector::select_discard_slot(hand, total_pips, player_health_ratio)
        } else {
            None
        };

        let discard_streamer = if let Some(slot) = discard_slot {
            Some(CombatActuator::create_discard_streamer(
                scaler,
                current_pos,
                slot,
                hand.len(),
                rng,
            )?)
        } else {
            None
        };

        let draw_start_pos = if let Some(slot) = discard_slot {
            // After discard, cursor moves from card center to Draw button
            let card_norm = crate::normalized_combat_layout::NormalizedCombatLayout::card_center(
                slot,
                hand.len(),
            )
            .map_err(InteractionError::KinematicsFailure)?;
            scaler.normalized_to_physical(card_norm)
        } else {
            current_pos
        };

        let draw_streamer = CombatActuator::create_draw_streamer(scaler, draw_start_pos, rng)?;

        Ok(Self {
            discard_slot,
            target_tc,
            discard_streamer,
            draw_streamer,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::normalized_interaction::InteractionViewport;

    #[test]
    fn test_quiver_initialization_and_starter_kit() {
        let quiver = SideboardQuiver::with_starter_kit(MagicSchool::Fire);
        assert_eq!(quiver.max_capacity(), 30);
        assert_eq!(quiver.total_cards(), 11);
        assert!(!quiver.is_empty());
        assert!(!quiver.is_full());

        assert_eq!(quiver.count_by_category(TcCategory::EmergencyHeal), 2);
        assert_eq!(quiver.count_by_category(TcCategory::ShieldWard), 2);
        assert_eq!(quiver.count_by_category(TcCategory::DamageBuff), 2);
        assert_eq!(quiver.count_by_category(TcCategory::FinishingDamage), 2);
        assert_eq!(quiver.count_by_category(TcCategory::PierceWard), 1);
        assert_eq!(quiver.count_by_category(TcCategory::CleanseCharm), 1);
        assert_eq!(quiver.count_by_category(TcCategory::SchoolPrism), 1);
    }

    #[test]
    fn test_quiver_draw_and_stock_depletion() {
        let mut quiver = SideboardQuiver::new(10);
        let tc1 = TreasureCard::new(
            1,
            "Pixie",
            MagicSchool::Life,
            2,
            SpellCardType::HealSelf,
            TcCategory::EmergencyHeal,
        )
        .with_heal(420.0);
        let tc2 = TreasureCard::new(
            2,
            "Satyr",
            MagicSchool::Life,
            4,
            SpellCardType::HealSelf,
            TcCategory::EmergencyHeal,
        )
        .with_heal(860.0);

        quiver.add_card(tc1).unwrap();
        quiver.add_card(tc2).unwrap();
        assert_eq!(quiver.total_cards(), 2);

        // With 3 pips, cannot draw 4-pip Satyr; draws 2-pip Pixie
        let drawn = quiver
            .draw_card_for_demand(TcCategory::EmergencyHeal, 3)
            .unwrap();
        assert_eq!(drawn.name, "Pixie");
        assert_eq!(quiver.total_cards(), 1);
        assert_eq!(quiver.draw_count(), 1);

        // With 4 pips, draws remaining Satyr
        let drawn2 = quiver
            .draw_card_for_demand(TcCategory::EmergencyHeal, 4)
            .unwrap();
        assert_eq!(drawn2.name, "Satyr");
        assert_eq!(quiver.total_cards(), 0);
        assert_eq!(quiver.draw_count(), 2);

        // Third attempt returns None (exhausted)
        assert!(quiver
            .draw_card_for_demand(TcCategory::EmergencyHeal, 4)
            .is_none());
    }

    #[test]
    fn test_emergency_heal_demand_evaluation() {
        let config = TcDrawPolicyConfig::default();
        let quiver = SideboardQuiver::with_starter_kit(MagicSchool::Fire);
        let pips = CombatPips::new(2, 0, 0); // 2 regular pips
        let mut player = CombatantState::new(7, "Hero", MagicSchool::Fire, 500.0);
        player.current_health = 100.0; // 20% health (<= 35%)
        let enemies = vec![CombatantState::new(0, "Mob", MagicSchool::Ice, 300.0)];

        // Hand has only damage cards, no healing
        let hand = vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0)];

        let demand = TcDrawEvaluator::evaluate_demand(
            &config, &quiver, &pips, &hand, &player, &enemies, 1.2,
        );

        assert!(demand.is_some());
        let d = demand.unwrap();
        assert_eq!(d.category, TcCategory::EmergencyHeal);
        assert!(matches!(
            d.reason,
            TcDemandReason::EmergencyHealNeeded { .. }
        ));
    }

    #[test]
    fn test_finishing_lethal_strike_demand_evaluation() {
        let config = TcDrawPolicyConfig::default();
        let quiver = SideboardQuiver::with_starter_kit(MagicSchool::Fire);
        let pips = CombatPips::new(3, 0, 0); // 3 regular pips
        let mut player = CombatantState::new(7, "Hero", MagicSchool::Fire, 500.0);
        player.current_health = 450.0; // 90% health
                                       // Enemy has 350 health: Firecat (100 * 1.2 = 120) cannot kill, but TC Sunbird (345 * 1.2 = 414) is lethal!
        let enemies = vec![CombatantState::new(0, "Boss", MagicSchool::Ice, 350.0)];

        let hand = vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )
        .with_damage(100.0)];

        let demand = TcDrawEvaluator::evaluate_demand(
            &config, &quiver, &pips, &hand, &player, &enemies, 1.2,
        );

        assert!(demand.is_some());
        let d = demand.unwrap();
        assert_eq!(d.category, TcCategory::FinishingDamage);
        assert_eq!(d.target_enemy_index, Some(0));
    }

    #[test]
    fn test_discard_selector_chooses_dead_card() {
        let hand = vec![
            CombatCardCandidate::new(
                0,
                "Firecat",
                MagicSchool::Fire,
                1,
                SpellCardType::DamageSingle,
            )
            .with_damage(100.0),
            CombatCardCandidate::new(
                1,
                "Fire Blade",
                MagicSchool::Fire,
                0,
                SpellCardType::BladeSelf,
            ),
            CombatCardCandidate::new(
                2,
                "Fire Blade",
                MagicSchool::Fire,
                0,
                SpellCardType::BladeSelf,
            ), // duplicate
            CombatCardCandidate::new(
                3,
                "Heck Hound",
                MagicSchool::Fire,
                7,
                SpellCardType::DamageOverTime,
            ), // 7 pips with 2 pips
        ];

        // Should discard dead 7-pip Heck Hound when player has 2 pips
        let discard_slot = DiscardSelector::select_discard_slot(&hand, 2, 0.80);
        assert_eq!(discard_slot, Some(3));

        // When all cards have low pips, should discard duplicate blade (slot 2)
        let hand_low_pips = vec![
            CombatCardCandidate::new(
                0,
                "Firecat",
                MagicSchool::Fire,
                1,
                SpellCardType::DamageSingle,
            ),
            CombatCardCandidate::new(
                1,
                "Fire Blade",
                MagicSchool::Fire,
                0,
                SpellCardType::BladeSelf,
            ),
            CombatCardCandidate::new(
                2,
                "Fire Blade",
                MagicSchool::Fire,
                0,
                SpellCardType::BladeSelf,
            ),
        ];
        let discard_dup = DiscardSelector::select_discard_slot(&hand_low_pips, 2, 0.80);
        assert_eq!(discard_dup, Some(2));
    }

    #[test]
    fn test_tc_draw_plan_actuation_generation() {
        let mut quiver = SideboardQuiver::with_starter_kit(MagicSchool::Fire);
        let mut rng = FastPrng::new(9999);
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        let demand = TcDrawDemand {
            category: TcCategory::EmergencyHeal,
            reason: TcDemandReason::EmergencyHealNeeded {
                current_health: 100.0,
                max_health: 500.0,
                health_ratio: 0.20,
            },
            target_enemy_index: None,
        };

        // Hand is full (7 cards) -> must discard
        let hand: Vec<CombatCardCandidate> = (0..7)
            .map(|i| {
                CombatCardCandidate::new(
                    i,
                    format!("Card{}", i),
                    MagicSchool::Fire,
                    (i as u32) + 1,
                    SpellCardType::DamageSingle,
                )
            })
            .collect();

        let pips = CombatPips::new(2, 0, 0);
        let plan = TcDrawPlan::plan_execution(
            &demand,
            &mut quiver,
            &hand,
            &pips,
            0.20,
            7,
            &scaler,
            Point2D::new(400.0, 400.0),
            &mut rng,
        )
        .expect("Valid TC draw plan");

        assert_eq!(plan.target_tc.name, "Pixie");
        assert!(plan.discard_slot.is_some());
        assert!(plan.discard_streamer.is_some());
        assert_eq!(quiver.total_cards(), 10); // 1 drawn
        assert_eq!(quiver.draw_count(), 1);
    }
}
