//! `inventory_manager`: Gear upgrade comparator, protected-item whitelist, and backpack/gold planner.
//!
//! # Safety Invariants (`AGENTS.md`)
//! - Never sells equipped, locked, quest, reagent, pet-snack, or Crown/raid gear items.
//! - Evaluates strict stat upgrades per `GearSlot` before liquidating surplus backpack items.
//! - Prevents gold overflow (`max_gold`) by routing excess gold to gold-only sinks
//!   (Empower TCs, Bazaar reagents) — Crown Shop purchases are strictly excluded.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::combat_turn_evaluator::MagicSchool;

/// Equipment slot for wearable wizard gear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GearSlot {
    Hat,
    Robe,
    Boots,
    Wand,
    Athame,
    Amulet,
    Ring,
    Deck,
    Mount,
}

/// High-level item category in the backpack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemCategory {
    Equipment(GearSlot),
    Pet,
    PetSnack,
    Reagent,
    TreasureCard,
    Housing,
    Jewel,
    QuestItem,
    Trash,
}

/// Core combat & utility stats on a piece of equipment.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GearStats {
    pub max_health: f64,
    pub damage_percent: f64,
    pub universal_resist_percent: f64,
    pub power_pip_percent: f64,
    pub accuracy_percent: f64,
    pub pierce_percent: f64,
    pub critical_rating: f64,
    pub speed_boost_percent: f64,
    pub grants_key_item_card: bool,
}

/// Single item observed in the wizard's backpack or equipped loadout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InventoryItem {
    pub item_id: String,
    pub name: String,
    pub category: ItemCategory,
    pub school_requirement: Option<MagicSchool>,
    pub level_requirement: u32,
    pub is_equipped: bool,
    pub is_locked: bool,
    pub is_crown_or_raid_gear: bool,
    pub is_auctionable: bool,
    pub bazaar_gold_value: u32,
    pub quick_sell_gold_value: u32,
    pub stats: GearStats,
}

impl Default for InventoryItem {
    fn default() -> Self {
        Self {
            item_id: String::new(),
            name: String::new(),
            category: ItemCategory::Trash,
            school_requirement: None,
            level_requirement: 1,
            is_equipped: false,
            is_locked: false,
            is_crown_or_raid_gear: false,
            is_auctionable: true,
            bazaar_gold_value: 100,
            quick_sell_gold_value: 25,
            stats: GearStats::default(),
        }
    }
}

/// Gold-only sinks when approaching the character gold cap (Crown Shop strictly excluded).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoldSinkKind {
    BuyEmpowerTreasureCards,
    BuyBazaarReagents,
}

/// Concrete inventory management action emitted in execution order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InventoryAction {
    EquipUpgrade {
        item_id: String,
        name: String,
        slot: GearSlot,
        score_gain: f64,
    },
    MoveToBank {
        item_id: String,
        name: String,
        reason: String,
    },
    SellAtBazaar {
        item_id: String,
        name: String,
        expected_gold: u32,
    },
    QuickSell {
        item_id: String,
        name: String,
        expected_gold: u32,
    },
    GoldSinkPurchase {
        sink: GoldSinkKind,
        budget_gold: u32,
        rationale: String,
    },
}

/// Input snapshot for `InventoryManager::plan_cleanup`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InventorySnapshot {
    pub wizard_level: u32,
    pub wizard_school: MagicSchool,
    pub current_gold: u32,
    pub max_gold: u32,
    pub backpack_capacity: u32,
    pub bazaar_accessible: bool,
    pub items: Vec<InventoryItem>,
}

impl Default for InventorySnapshot {
    fn default() -> Self {
        Self {
            wizard_level: 1,
            wizard_school: MagicSchool::Fire,
            current_gold: 1_000,
            max_gold: 50_000,
            backpack_capacity: 80,
            bazaar_accessible: true,
            items: Vec::new(),
        }
    }
}

/// Output plan from `InventoryManager::plan_cleanup`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryCleanupPlan {
    pub actions: Vec<InventoryAction>,
    pub protected_count: usize,
    pub projected_gold: u32,
    pub projected_slots_freed: usize,
}

/// Policy configuration for `InventoryManager`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InventoryPolicyConfig {
    pub min_upgrade_score_delta: f64,
    pub bazaar_min_value_over_quicksell: u32,
    pub gold_cap_safety_ratio: f64,
    pub gold_reserve_floor: u32,
}

impl Default for InventoryPolicyConfig {
    fn default() -> Self {
        Self {
            min_upgrade_score_delta: 2.0,
            bazaar_min_value_over_quicksell: 200,
            gold_cap_safety_ratio: 0.95,
            gold_reserve_floor: 5_000,
        }
    }
}

/// Deterministic gear upgrade & inventory cleanup planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct InventoryManager {
    pub config: InventoryPolicyConfig,
}

impl InventoryManager {
    pub fn new(config: InventoryPolicyConfig) -> Self {
        Self { config }
    }

    /// Computes a composite combat utility score for a piece of equipment.
    pub fn score_gear(stats: &GearStats, slot: GearSlot) -> f64 {
        if slot == GearSlot::Mount {
            return stats.speed_boost_percent * 10.0 + stats.damage_percent * 15.0;
        }
        stats.damage_percent * 12.0
            + stats.universal_resist_percent * 10.0
            + stats.pierce_percent * 14.0
            + stats.power_pip_percent * 6.0
            + stats.accuracy_percent * 5.0
            + stats.max_health * 0.08
            + stats.critical_rating * 0.15
            + if stats.grants_key_item_card {
                35.0
            } else {
                0.0
            }
    }

    /// Returns `true` if `item` must never be sold (locked, quest, reagent, snack, jewel, pet, or raid/Crown gear).
    pub fn is_protected(item: &InventoryItem) -> bool {
        if item.is_equipped || item.is_locked || item.is_crown_or_raid_gear {
            return true;
        }
        matches!(
            item.category,
            ItemCategory::Pet
                | ItemCategory::PetSnack
                | ItemCategory::Reagent
                | ItemCategory::Jewel
                | ItemCategory::QuestItem
        )
    }

    /// Evaluates gear upgrades first, then plans safe banking, Bazaar/quick-sell liquidation, and gold-cap sinks.
    pub fn plan_cleanup(&self, snap: &InventorySnapshot) -> InventoryCleanupPlan {
        let mut actions = Vec::new();
        let mut equipped_scores: BTreeMap<GearSlot, f64> = BTreeMap::new();
        let mut best_upgrade: BTreeMap<GearSlot, (&InventoryItem, f64)> = BTreeMap::new();

        for item in &snap.items {
            if let ItemCategory::Equipment(slot) = item.category {
                let s = Self::score_gear(&item.stats, slot);
                if item.is_equipped {
                    let prev = equipped_scores.get(&slot).copied().unwrap_or(0.0);
                    if s > prev {
                        equipped_scores.insert(slot, s);
                    }
                }
            }
        }

        // 1. Identify best strict gear upgrade per slot that the wizard can equip right now.
        for item in &snap.items {
            if item.is_equipped {
                continue;
            }
            if let ItemCategory::Equipment(slot) = item.category {
                if item.level_requirement > snap.wizard_level {
                    continue;
                }
                if let Some(req_school) = item.school_requirement {
                    if req_school != snap.wizard_school {
                        continue;
                    }
                }
                let candidate_score = Self::score_gear(&item.stats, slot);
                let current_score = equipped_scores.get(&slot).copied().unwrap_or(0.0);
                let gain = candidate_score - current_score;
                if gain >= self.config.min_upgrade_score_delta {
                    let replace = best_upgrade
                        .get(&slot)
                        .map(|(_, best_gain)| gain > *best_gain)
                        .unwrap_or(true);
                    if replace {
                        best_upgrade.insert(slot, (item, gain));
                    }
                }
            }
        }

        let mut promoted_ids: Vec<&str> = Vec::new();
        for (slot, (item, gain)) in &best_upgrade {
            promoted_ids.push(item.item_id.as_str());
            actions.push(InventoryAction::EquipUpgrade {
                item_id: item.item_id.clone(),
                name: item.name.clone(),
                slot: *slot,
                score_gain: *gain,
            });
        }

        // 2. Check gold sink requirement before selling if already near gold cap.
        let mut projected_gold = snap.current_gold;
        let gold_ceiling = (f64::from(snap.max_gold) * self.config.gold_cap_safety_ratio) as u32;
        if snap.max_gold > 0 && projected_gold >= gold_ceiling {
            let spendable = projected_gold.saturating_sub(snap.max_gold / 2);
            if spendable > self.config.gold_reserve_floor {
                actions.push(InventoryAction::GoldSinkPurchase {
                    sink: GoldSinkKind::BuyEmpowerTreasureCards,
                    budget_gold: spendable,
                    rationale: format!(
                        "Gold ({projected_gold}/{}) at safety cap; converting {spendable} gold into Empower TCs",
                        snap.max_gold
                    ),
                });
                projected_gold = projected_gold.saturating_sub(spendable);
            }
        }

        // 3. Route remaining unequipped items: protect, bank valuable off-school raid gear, or sell.
        let mut protected_count = 0usize;
        let mut projected_slots_freed = 0usize;

        for item in &snap.items {
            if promoted_ids.contains(&item.item_id.as_str()) {
                continue;
            }
            if Self::is_protected(item) {
                protected_count += 1;
                if !item.is_equipped
                    && item.is_crown_or_raid_gear
                    && item.school_requirement.is_some()
                    && item.school_requirement != Some(snap.wizard_school)
                {
                    actions.push(InventoryAction::MoveToBank {
                        item_id: item.item_id.clone(),
                        name: item.name.clone(),
                        reason: String::from("Off-school raid/Crown gear; stashing in Shared Bank"),
                    });
                    projected_slots_freed += 1;
                }
                continue;
            }

            // Future equippable upgrade above current wizard level (within 5 levels): keep!
            if let ItemCategory::Equipment(slot) = item.category {
                if item.level_requirement > snap.wizard_level
                    && item.level_requirement <= snap.wizard_level + 5
                    && (item.school_requirement.is_none()
                        || item.school_requirement == Some(snap.wizard_school))
                {
                    let cur = equipped_scores.get(&slot).copied().unwrap_or(0.0);
                    if Self::score_gear(&item.stats, slot)
                        > cur + self.config.min_upgrade_score_delta
                    {
                        protected_count += 1;
                        continue;
                    }
                }
            }

            let use_bazaar = snap.bazaar_accessible
                && item.is_auctionable
                && item.bazaar_gold_value
                    >= item.quick_sell_gold_value + self.config.bazaar_min_value_over_quicksell;
            let sale_value = if use_bazaar {
                item.bazaar_gold_value
            } else {
                item.quick_sell_gold_value
            };

            if snap.max_gold > 0 && projected_gold.saturating_add(sale_value) > snap.max_gold {
                // Stop selling before overflowing gold cap; emit a gold sink if possible.
                let sink_budget = projected_gold.saturating_sub(snap.max_gold / 2);
                if sink_budget > self.config.gold_reserve_floor {
                    actions.push(InventoryAction::GoldSinkPurchase {
                        sink: GoldSinkKind::BuyBazaarReagents,
                        budget_gold: sink_budget,
                        rationale: String::from(
                            "Preventing sale gold overflow via Bazaar reagent sink",
                        ),
                    });
                    projected_gold = projected_gold.saturating_sub(sink_budget);
                } else {
                    continue;
                }
            }

            projected_gold = projected_gold.saturating_add(sale_value);
            projected_slots_freed += 1;
            if use_bazaar {
                actions.push(InventoryAction::SellAtBazaar {
                    item_id: item.item_id.clone(),
                    name: item.name.clone(),
                    expected_gold: sale_value,
                });
            } else {
                actions.push(InventoryAction::QuickSell {
                    item_id: item.item_id.clone(),
                    name: item.name.clone(),
                    expected_gold: sale_value,
                });
            }
        }

        InventoryCleanupPlan {
            actions,
            protected_count,
            projected_gold,
            projected_slots_freed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inventory_manager_equips_upgrades_protects_valuables_and_sells_trash() {
        let mgr = InventoryManager::default();
        let snap = InventorySnapshot {
            wizard_level: 30,
            wizard_school: MagicSchool::Fire,
            current_gold: 48_500,
            max_gold: 50_000,
            backpack_capacity: 80,
            bazaar_accessible: true,
            items: alloc::vec![
                InventoryItem {
                    item_id: "wand-old".into(),
                    name: "Starter Wand".into(),
                    category: ItemCategory::Equipment(GearSlot::Wand),
                    is_equipped: true,
                    stats: GearStats::default(),
                    ..Default::default()
                },
                InventoryItem {
                    item_id: "wand-olympus".into(),
                    name: "Sky Iron Hasta".into(),
                    category: ItemCategory::Equipment(GearSlot::Wand),
                    level_requirement: 30,
                    is_crown_or_raid_gear: true,
                    stats: GearStats {
                        damage_percent: 10.0,
                        power_pip_percent: 10.0,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                InventoryItem {
                    item_id: "snack-1".into(),
                    name: "Fancy Yogurt".into(),
                    category: ItemCategory::PetSnack,
                    ..Default::default()
                },
                InventoryItem {
                    item_id: "raid-ice".into(),
                    name: "Senator's Frosty Tunic".into(),
                    category: ItemCategory::Equipment(GearSlot::Robe),
                    school_requirement: Some(MagicSchool::Ice),
                    level_requirement: 30,
                    is_crown_or_raid_gear: true,
                    ..Default::default()
                },
                InventoryItem {
                    item_id: "trash-hat".into(),
                    name: "Novice Cowl".into(),
                    category: ItemCategory::Equipment(GearSlot::Hat),
                    is_auctionable: true,
                    bazaar_gold_value: 600,
                    quick_sell_gold_value: 80,
                    ..Default::default()
                },
            ],
        };

        let plan = mgr.plan_cleanup(&snap);
        // 1. Equips Sky Iron Hasta
        assert!(plan.actions.iter().any(|a| matches!(
            a,
            InventoryAction::EquipUpgrade { item_id, slot: GearSlot::Wand, .. } if item_id == "wand-olympus"
        )));
        // 2. Triggers Empower TC gold sink because 48,500 / 50,000 >= 0.95
        assert!(plan.actions.iter().any(|a| matches!(
            a,
            InventoryAction::GoldSinkPurchase {
                sink: GoldSinkKind::BuyEmpowerTreasureCards,
                ..
            }
        )));
        // 3. Stashes off-school raid gear in Shared Bank
        assert!(plan.actions.iter().any(|a| matches!(
            a,
            InventoryAction::MoveToBank { item_id, .. } if item_id == "raid-ice"
        )));
        // 4. Sells auctionable Novice Cowl at Bazaar (never touches Fancy Yogurt snack!)
        assert!(plan.actions.iter().any(|a| matches!(
            a,
            InventoryAction::SellAtBazaar { item_id, .. } if item_id == "trash-hat"
        )));
        assert!(!plan.actions.iter().any(|a| match a {
            InventoryAction::SellAtBazaar { item_id, .. }
            | InventoryAction::QuickSell { item_id, .. } => item_id == "snack-1",
            _ => false,
        }));
    }
}
