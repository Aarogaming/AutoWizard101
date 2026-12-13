//! `bazaar_and_crafting_orchestrator`: Bazaar bulk vendor liquidation, rare reagent procurement,
//! and crafting station item synthesis engine.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Recipe Component Verification:
//!    Evaluates active crafting recipes across required crafting station types (Basic, Equipment, Card,
//!    Housing, Jewel) and Crafter Ranks (Novice through Visionary). Verifies required quantities of
//!    reagents and treasure cards against inventory before attempting synthesis.
//! 2. Transmutation Hierarchy:
//!    When rare or exotic reagents (e.g. Diamond, Black Pearl, Sunstone, Golden Pearl) are missing,
//!    checks known Card Crafting Station transmutation recipes to synthesize them from abundant base
//!    reagents (e.g. Stone Block, Black Lotus, Sandstone) before spending gold.
//! 3. Bazaar Bulk Trading & Gold Reserve Safeguards:
//!    - Purchases missing reagents in batches up to 100 units, strictly preserving a configured gold reserve
//!      (default: 5,000 gold) to prevent stranding vital recovery potion purchases.
//!    - Liquidates surplus common reagents exceeding a stockpile ceiling (default: 150 units), strictly
//!      preventing sales if player gold would overflow the character gold capacity (default: 500,000 gold).
//! 4. Crafting Slot Cooldown Scheduling:
//!    Tracks per-slot synthesis cooldown timers according to Crafter Rank slot capacity (2 to 9 slots).
//!    Rejects premature synthesis attempts and accurately computes wait intervals until slot availability.
//! 5. Crown Shop / Speedup Purchase Exclusion Guard:
//!    Per `AGENTS.md`: "Volume changes and Crown Shop purchases are excluded."
//!    Any UI prompt offering to bypass slot cooldowns with Crowns (e.g. "Speed up with 50 Crowns"),
//!    purchase recipes with Crowns, or buy items via Crown Shop triggers an immediate hard block,
//!    emits an emergency `VK_ESCAPE` (0x1B) dismiss pulse, and logs an audit latch.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry,
};

/// The `w101.economy.craft-and-trade` capability: advance the crafting session by one step.
pub struct CraftStep;

/// The arguments of [`BazaarAndCraftingOrchestrator::step`].
pub struct CraftStepRequest<'a> {
    pub now_ms: f64,
    pub prompt_text: Option<&'a str>,
    pub target_recipe: Option<&'a CraftingRecipe>,
    pub current_station: Option<CraftingStationKind>,
    pub supervisor: &'a DispatchSupervisor,
    pub verified: bool,
}

impl Capability for CraftStep {
    const ID: &'static str = "w101.economy.craft-and-trade";
    type Request<'a> = CraftStepRequest<'a>;
    type Response = BazaarCraftingStepReceipt;
}

impl CapabilityProviderMut<CraftStep> for BazaarAndCraftingOrchestrator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: CraftStepRequest<'_>) -> BazaarCraftingStepReceipt {
        self.step(
            r.now_ms,
            r.prompt_text,
            r.target_recipe,
            r.current_station,
            r.supervisor,
            r.verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.economy.craft-and-trade",
        inputs: &[
            "prompt-text",
            "target-recipe",
            "current-station",
            "supervisor",
        ],
        outputs: &["input-events"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Intent,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

/// Crafting station categories recognized in Wizard101.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CraftingStationKind {
    /// Basic table for starter athames, rings, and housing items.
    Basic,
    /// Equipment anvil for hats, robes, boots, athames, rings, and decks.
    Equipment,
    /// Card easel for spell treasure cards and reagent transmutations.
    Card,
    /// Housing easel for castle blocks, furniture, and teleporters.
    Housing,
    /// Jewel workbench for crafting tear, square, circle, triangle, and star jewels.
    Jewel,
}

/// Official Crafter Rank progression governing available crafting slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CrafterRank {
    Novice,
    Apprentice,
    Initiate,
    Adept,
    Master,
    Grandmaster,
    Legendary,
    Transcendent,
    Promethean,
    Champion,
    Visionary,
}

impl CrafterRank {
    /// Maximum concurrent crafting cooldown slots unlocked at this rank.
    pub const fn max_crafting_slots(&self) -> u8 {
        match self {
            CrafterRank::Novice | CrafterRank::Apprentice => 2,
            CrafterRank::Initiate | CrafterRank::Adept => 3,
            CrafterRank::Master => 4,
            CrafterRank::Grandmaster => 5,
            CrafterRank::Legendary => 6,
            CrafterRank::Transcendent => 7,
            CrafterRank::Promethean => 8,
            CrafterRank::Champion | CrafterRank::Visionary => 9,
        }
    }
}

/// Required component ingredient for a crafting recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeIngredient {
    pub name: String,
    pub quantity: u32,
}

/// A structured crafting or transmutation recipe specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftingRecipe {
    pub recipe_id: String,
    pub name: String,
    pub output_item: String,
    pub output_quantity: u32,
    pub station_required: CraftingStationKind,
    pub rank_required: CrafterRank,
    pub reagents: Vec<RecipeIngredient>,
    pub treasure_cards: Vec<RecipeIngredient>,
    pub cooldown_duration_ms: f64,
    pub is_transmute: bool,
}

/// Individual crafting slot tracking busy state and cooldown completion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CraftingSlot {
    pub slot_id: u8,
    pub busy_until_ms: f64,
}

impl CraftingSlot {
    pub fn new(slot_id: u8) -> Self {
        Self {
            slot_id,
            busy_until_ms: 0.0,
        }
    }

    pub fn is_free(&self, now_ms: f64) -> bool {
        now_ms >= self.busy_until_ms
    }

    pub fn remaining_cooldown_ms(&self, now_ms: f64) -> f64 {
        (self.busy_until_ms - now_ms).max(0.0)
    }
}

/// Outcome decision when evaluating a crafting synthesis request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CraftingSynthesisDecision {
    /// All reagents, cards, station, rank, and slot prerequisites are satisfied.
    ReadyToSynthesize { recipe_id: String, slot_id: u8 },
    /// One or more required crafting reagents are deficient.
    MissingReagents { missing: Vec<RecipeIngredient> },
    /// One or more required treasure cards are deficient.
    MissingTreasureCards { missing: Vec<RecipeIngredient> },
    /// All crafting slots are currently undergoing cooldown.
    NoSlotsAvailable { next_slot_free_in_ms: f64 },
    /// Current station does not match the required station type.
    WrongStation {
        required: CraftingStationKind,
        current: CraftingStationKind,
    },
    /// Crafter rank is insufficient for this recipe.
    RankTooLow {
        required: CrafterRank,
        current: CrafterRank,
    },
    /// Crown speedup or Crown purchase detected; strictly prohibited.
    CrownSpeedupBlocked,
}

/// Policy governing Bazaar trading thresholds, stockpile reserves, and gold safety.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BazaarPolicy {
    /// Minimum gold to preserve for emergency potion refills or mark teleports (default: 5,000).
    pub min_gold_reserve: u32,
    /// Absolute maximum character gold capacity to avoid selling into overflow (default: 500,000).
    pub max_gold_cap: u32,
    /// Maximum count of a single reagent to hoard; any excess count is eligible for liquidation (default: 150).
    pub max_reagent_stockpile: u32,
    /// Maximum units to trade in a single transaction (default: 100).
    pub max_batch_size: u32,
}

impl BazaarPolicy {
    /// The policy read from a catalog's `/bazaar_policy`. Errors on a missing or ill-typed key.
    pub fn from_pack_policy(raw: &str) -> Result<Self, alloc::string::String> {
        let p = maelstrom_core::policy_tables::PackPolicy::parse(raw, "/bazaar_policy")?;
        Ok(Self {
            min_gold_reserve: p.whole("min_gold_reserve")?,
            max_gold_cap: p.whole("max_gold_cap")?,
            max_reagent_stockpile: p.whole("max_reagent_stockpile")?,
            max_batch_size: p.whole("max_batch_size")?,
        })
    }
}

impl Default for BazaarPolicy {
    /// The W101 pack's policy (`gardening_and_bazaar_catalog.json`). If the embedded file ever
    /// fails to parse, nothing is bought, sold or liquidated: the reserve is unreachable, the
    /// cap and batch are zero.
    fn default() -> Self {
        Self::from_pack_policy(crate::gardening_session_orchestrator::PACK_GARDEN_BAZAAR_CATALOG)
            .unwrap_or(Self {
                min_gold_reserve: u32::MAX,
                max_gold_cap: 0,
                max_reagent_stockpile: u32::MAX,
                max_batch_size: 0,
            })
    }
}

/// Recommended or planned Bazaar transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BazaarTransaction {
    BuyReagent {
        reagent_name: String,
        quantity: u32,
        unit_price: u32,
        total_cost: u32,
    },
    SellSurplusReagent {
        reagent_name: String,
        quantity: u32,
        unit_price: u32,
        total_revenue: u32,
    },
    SellSurplusEquipment {
        item_name: String,
        unit_price: u32,
    },
}

/// High-level operational phase for the Bazaar & Crafting orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BazaarAndCraftingPhase {
    /// Standing idle; awaiting synthesis or liquidation directives.
    Inactive,
    /// Browsing Bazaar listings or searching for deficient reagents.
    BazaarBrowsing,
    /// Executing approved purchase or surplus liquidation transactions.
    BazaarTrading,
    /// Transmuting raw reagents into refined materials at a Card Station.
    TransmutingReagents,
    /// Interacting with a Crafting Station and confirming recipe synthesis.
    AtCraftingStation,
    /// All slots busy; awaiting cooldown expiration.
    WaitingOnCooldown,
}

/// Telemetry and historical statistics for crafting and bazaar interactions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BazaarCraftingStats {
    pub total_items_crafted: u32,
    pub total_reagents_transmuted: u32,
    pub total_reagents_purchased: u32,
    pub total_reagents_sold: u32,
    pub total_gold_spent: u64,
    pub total_gold_earned: u64,
    pub total_crown_speedups_blocked: u32,
}

/// Step receipt returned on each orchestration cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct BazaarCraftingStepReceipt {
    pub phase: BazaarAndCraftingPhase,
    pub events: Vec<InputEvent>,
    pub decision: Option<CraftingSynthesisDecision>,
    pub transaction: Option<BazaarTransaction>,
    pub crown_blocked: bool,
}

/// Configuration settings for the Bazaar and Crafting Orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BazaarAndCraftingConfig {
    pub policy: BazaarPolicy,
    pub rank: CrafterRank,
    pub interact_key_code: u32,
    pub confirm_key_code: u32,
    pub dismiss_key_code: u32,
    pub action_debounce_ms: f64,
}

impl Default for BazaarAndCraftingConfig {
    fn default() -> Self {
        Self {
            policy: BazaarPolicy::default(),
            rank: CrafterRank::Novice,
            interact_key_code: 0x58, // VK_X
            confirm_key_code: 0x0D,  // VK_RETURN
            dismiss_key_code: 0x1B,  // VK_ESCAPE
            action_debounce_ms: 300.0,
        }
    }
}

/// Top-level Bazaar and Crafting Orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BazaarAndCraftingOrchestrator {
    config: BazaarAndCraftingConfig,
    stats: BazaarCraftingStats,
    phase: BazaarAndCraftingPhase,
    slots: Vec<CraftingSlot>,
    reagent_inventory: BTreeMap<String, u32>,
    tc_inventory: BTreeMap<String, u32>,
    known_recipes: Vec<CraftingRecipe>,
    last_action_time_ms: f64,
}

impl BazaarAndCraftingOrchestrator {
    /// Constructs a new `BazaarAndCraftingOrchestrator`.
    pub fn new(config: BazaarAndCraftingConfig) -> Self {
        let max_slots = config.rank.max_crafting_slots();
        let mut slots = Vec::with_capacity(max_slots as usize);
        for i in 0..max_slots {
            slots.push(CraftingSlot::new(i));
        }

        Self {
            config,
            stats: BazaarCraftingStats::default(),
            phase: BazaarAndCraftingPhase::Inactive,
            slots,
            reagent_inventory: BTreeMap::new(),
            tc_inventory: BTreeMap::new(),
            known_recipes: Vec::new(),
            last_action_time_ms: -1_000.0,
        }
    }

    /// Accessors
    pub fn config(&self) -> &BazaarAndCraftingConfig {
        &self.config
    }

    pub fn stats(&self) -> &BazaarCraftingStats {
        &self.stats
    }

    pub fn phase(&self) -> BazaarAndCraftingPhase {
        self.phase
    }

    pub fn slots(&self) -> &[CraftingSlot] {
        &self.slots
    }

    pub fn reagent_count(&self, reagent_name: &str) -> u32 {
        self.reagent_inventory
            .get(reagent_name)
            .copied()
            .unwrap_or(0)
    }

    pub fn tc_count(&self, tc_name: &str) -> u32 {
        self.tc_inventory.get(tc_name).copied().unwrap_or(0)
    }

    /// Sets or adjusts inventory count for a crafting reagent.
    pub fn set_reagent_count(&mut self, reagent_name: &str, count: u32) {
        if count == 0 {
            self.reagent_inventory.remove(reagent_name);
        } else {
            self.reagent_inventory
                .insert(reagent_name.to_string(), count);
        }
    }

    /// Adds harvested or purchased reagents to inventory.
    pub fn add_reagents(&mut self, reagent_name: &str, count: u32) {
        let entry = self
            .reagent_inventory
            .entry(reagent_name.to_string())
            .or_insert(0);
        *entry = entry.saturating_add(count);
    }

    /// Sets or adjusts inventory count for a treasure card.
    pub fn set_tc_count(&mut self, tc_name: &str, count: u32) {
        if count == 0 {
            self.tc_inventory.remove(tc_name);
        } else {
            self.tc_inventory.insert(tc_name.to_string(), count);
        }
    }

    /// Registers a known crafting or transmutation recipe.
    pub fn register_recipe(&mut self, recipe: CraftingRecipe) {
        self.known_recipes
            .retain(|r| r.recipe_id != recipe.recipe_id);
        self.known_recipes.push(recipe);
    }

    /// Promotes crafter rank and expands available crafting slot pool.
    pub fn set_rank(&mut self, rank: CrafterRank) {
        self.config.rank = rank;
        let max_slots = rank.max_crafting_slots();
        while self.slots.len() < max_slots as usize {
            self.slots.push(CraftingSlot::new(self.slots.len() as u8));
        }
        self.slots.truncate(max_slots as usize);
    }

    /// Evaluates whether a recipe can be synthesized given current inventory, station, rank, and slots.
    pub fn evaluate_synthesis(
        &self,
        recipe: &CraftingRecipe,
        current_station: CraftingStationKind,
        now_ms: f64,
    ) -> CraftingSynthesisDecision {
        // 1. Check crafter rank requirement
        if self.config.rank < recipe.rank_required {
            return CraftingSynthesisDecision::RankTooLow {
                required: recipe.rank_required,
                current: self.config.rank,
            };
        }

        // 2. Check station kind requirement
        if current_station != recipe.station_required {
            return CraftingSynthesisDecision::WrongStation {
                required: recipe.station_required,
                current: current_station,
            };
        }

        // 3. Check reagent requirements
        let mut missing_reagents = Vec::new();
        for req in &recipe.reagents {
            let have = self.reagent_count(&req.name);
            if have < req.quantity {
                missing_reagents.push(RecipeIngredient {
                    name: req.name.clone(),
                    quantity: req.quantity - have,
                });
            }
        }
        if !missing_reagents.is_empty() {
            return CraftingSynthesisDecision::MissingReagents {
                missing: missing_reagents,
            };
        }

        // 4. Check treasure card requirements
        let mut missing_tcs = Vec::new();
        for req in &recipe.treasure_cards {
            let have = self.tc_count(&req.name);
            if have < req.quantity {
                missing_tcs.push(RecipeIngredient {
                    name: req.name.clone(),
                    quantity: req.quantity - have,
                });
            }
        }
        if !missing_tcs.is_empty() {
            return CraftingSynthesisDecision::MissingTreasureCards {
                missing: missing_tcs,
            };
        }

        // 5. Transmutes do not consume crafting cooldown slots; they are instantaneous
        if recipe.is_transmute {
            return CraftingSynthesisDecision::ReadyToSynthesize {
                recipe_id: recipe.recipe_id.clone(),
                slot_id: 0,
            };
        }

        // 6. Check available crafting slots
        for slot in &self.slots {
            if slot.is_free(now_ms) {
                return CraftingSynthesisDecision::ReadyToSynthesize {
                    recipe_id: recipe.recipe_id.clone(),
                    slot_id: slot.slot_id,
                };
            }
        }

        // All slots undergoing cooldown; determine earliest free timestamp
        let min_cooldown = self
            .slots
            .iter()
            .map(|s| s.remaining_cooldown_ms(now_ms))
            .fold(f64::INFINITY, f64::min);

        CraftingSynthesisDecision::NoSlotsAvailable {
            next_slot_free_in_ms: min_cooldown,
        }
    }

    /// Evaluates Bazaar purchasing and liquidation plans against player gold reserves and stockpiles.
    pub fn plan_bazaar_trades(
        &self,
        current_gold: u32,
        target_recipe: Option<&CraftingRecipe>,
        bazaar_listings: &BTreeMap<String, (u32, u32)>, // name -> (stock, unit_price)
    ) -> Vec<BazaarTransaction> {
        let mut plans = Vec::new();
        let policy = &self.config.policy;

        // 1. Purchases: Check missing reagents for the target recipe
        if let Some(recipe) = target_recipe {
            let mut available_budget = current_gold.saturating_sub(policy.min_gold_reserve);

            for req in &recipe.reagents {
                let have = self.reagent_count(&req.name);
                if have < req.quantity {
                    let needed = req.quantity - have;
                    if let Some(&(stock, unit_price)) = bazaar_listings.get(&req.name) {
                        if stock > 0 && unit_price > 0 {
                            let max_possible = needed.min(stock).min(policy.max_batch_size);
                            let affordable_qty = (available_budget / unit_price).min(max_possible);
                            if affordable_qty > 0 {
                                let total_cost = affordable_qty * unit_price;
                                available_budget = available_budget.saturating_sub(total_cost);
                                plans.push(BazaarTransaction::BuyReagent {
                                    reagent_name: req.name.clone(),
                                    quantity: affordable_qty,
                                    unit_price,
                                    total_cost,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 2. Liquidations: Check surplus reagents exceeding the hoard threshold
        let mut projected_gold = current_gold;
        for (name, &count) in &self.reagent_inventory {
            if count > policy.max_reagent_stockpile {
                let surplus = count - policy.max_reagent_stockpile;
                let sell_qty = surplus.min(policy.max_batch_size);

                // Fetch Bazaar unit sell price, defaulting to conservative estimate if not listed
                let unit_price = bazaar_listings
                    .get(name)
                    .map(|&(_, buy_price)| (buy_price * 4) / 10) // ~40% resale
                    .unwrap_or(20);

                let potential_revenue = sell_qty * unit_price;
                if projected_gold.saturating_add(potential_revenue) <= policy.max_gold_cap {
                    projected_gold = projected_gold.saturating_add(potential_revenue);
                    plans.push(BazaarTransaction::SellSurplusReagent {
                        reagent_name: name.clone(),
                        quantity: sell_qty,
                        unit_price,
                        total_revenue: potential_revenue,
                    });
                } else {
                    // Clamp quantity to avoid exceeding gold cap
                    let headroom = policy.max_gold_cap.saturating_sub(projected_gold);
                    if unit_price > 0 && headroom >= unit_price {
                        let clamped_qty = (headroom / unit_price).min(sell_qty);
                        if clamped_qty > 0 {
                            let rev = clamped_qty * unit_price;
                            projected_gold = projected_gold.saturating_add(rev);
                            plans.push(BazaarTransaction::SellSurplusReagent {
                                reagent_name: name.clone(),
                                quantity: clamped_qty,
                                unit_price,
                                total_revenue: rev,
                            });
                        }
                    }
                }
            }
        }

        plans
    }

    /// Evaluates if missing reagents can be resolved via an available Card Station transmutation.
    pub fn find_transmute_solution(&self, missing_reagent: &str) -> Option<&CraftingRecipe> {
        self.known_recipes.iter().find(|r| {
            r.is_transmute
                && r.output_item.eq_ignore_ascii_case(missing_reagent)
                && r.reagents
                    .iter()
                    .all(|req| self.reagent_count(&req.name) >= req.quantity)
        })
    }

    /// Core orchestration step executing crafting, trading, or fail-safe dismissal.
    pub fn step(
        &mut self,
        now_ms: f64,
        prompt_text: Option<&str>,
        target_recipe: Option<&CraftingRecipe>,
        current_station: Option<CraftingStationKind>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> BazaarCraftingStepReceipt {
        // 1. Crown Shop / Cooldown Speedup Exclusion Guard (`AGENTS.md`)
        // Dismiss pulse must dispatch unconditionally to protect player account even when supervisor is idle
        if let Some(text) = prompt_text {
            let lower = text.to_ascii_lowercase();
            if lower.contains("crown")
                || lower.contains("buy with crowns")
                || lower.contains("speed up")
            {
                self.stats.total_crown_speedups_blocked += 1;
                return BazaarCraftingStepReceipt {
                    phase: self.phase,
                    events: vec![
                        InputEvent::KeyDown {
                            key_code: self.config.dismiss_key_code,
                        },
                        InputEvent::KeyUp {
                            key_code: self.config.dismiss_key_code,
                        },
                    ],
                    decision: Some(CraftingSynthesisDecision::CrownSpeedupBlocked),
                    transaction: None,
                    crown_blocked: true,
                };
            }
        }

        // 2. Fail-safe supervisor check: loading screens, focus loss, or mouse activity aborts actions
        if !supervisor.may_dispatch(verified, false) {
            return BazaarCraftingStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                decision: None,
                transaction: None,
                crown_blocked: false,
            };
        }

        // 3. Debounce check
        if now_ms - self.last_action_time_ms < self.config.action_debounce_ms {
            return BazaarCraftingStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                decision: None,
                transaction: None,
                crown_blocked: false,
            };
        }

        // 4. Crafting Station synthesis execution
        if let (Some(recipe), Some(station)) = (target_recipe, current_station) {
            let decision = self.evaluate_synthesis(recipe, station, now_ms);

            match decision {
                CraftingSynthesisDecision::ReadyToSynthesize {
                    ref recipe_id,
                    slot_id,
                } => {
                    self.last_action_time_ms = now_ms;
                    self.phase = BazaarAndCraftingPhase::AtCraftingStation;

                    // Consume reagents
                    for req in &recipe.reagents {
                        let cur = self.reagent_count(&req.name);
                        self.set_reagent_count(&req.name, cur.saturating_sub(req.quantity));
                    }
                    // Consume treasure cards
                    for req in &recipe.treasure_cards {
                        let cur = self.tc_count(&req.name);
                        self.set_tc_count(&req.name, cur.saturating_sub(req.quantity));
                    }

                    // Put slot on cooldown if not a transmute
                    if !recipe.is_transmute {
                        if let Some(slot) = self.slots.get_mut(slot_id as usize) {
                            slot.busy_until_ms = now_ms + recipe.cooldown_duration_ms;
                        }
                        self.stats.total_items_crafted += 1;
                    } else {
                        self.stats.total_reagents_transmuted += 1;
                        self.add_reagents(&recipe.output_item, recipe.output_quantity);
                    }

                    let events = vec![
                        InputEvent::KeyDown {
                            key_code: self.config.confirm_key_code,
                        },
                        InputEvent::KeyUp {
                            key_code: self.config.confirm_key_code,
                        },
                    ];

                    return BazaarCraftingStepReceipt {
                        phase: self.phase,
                        events,
                        decision: Some(CraftingSynthesisDecision::ReadyToSynthesize {
                            recipe_id: recipe_id.clone(),
                            slot_id,
                        }),
                        transaction: None,
                        crown_blocked: false,
                    };
                }
                CraftingSynthesisDecision::NoSlotsAvailable { .. } => {
                    self.phase = BazaarAndCraftingPhase::WaitingOnCooldown;
                    return BazaarCraftingStepReceipt {
                        phase: self.phase,
                        events: Vec::new(),
                        decision: Some(decision),
                        transaction: None,
                        crown_blocked: false,
                    };
                }
                _ => {
                    return BazaarCraftingStepReceipt {
                        phase: self.phase,
                        events: Vec::new(),
                        decision: Some(decision),
                        transaction: None,
                        crown_blocked: false,
                    };
                }
            }
        }

        // 5. Default idle step
        BazaarCraftingStepReceipt {
            phase: self.phase,
            events: Vec::new(),
            decision: None,
            transaction: None,
            crown_blocked: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Canonical Crafting & Transmutation Recipes
// ---------------------------------------------------------------------------

/// Eudora Tangletree starter quest recipe: Novice Ring of Insight.
pub fn starter_novice_ring() -> CraftingRecipe {
    CraftingRecipe {
        recipe_id: "recipe_novice_ring_insight".to_string(),
        name: "Novice Ring of Insight".to_string(),
        output_item: "Novice Ring of Insight".to_string(),
        output_quantity: 1,
        station_required: CraftingStationKind::Basic,
        rank_required: CrafterRank::Novice,
        reagents: vec![
            RecipeIngredient {
                name: "Cat Tail".to_string(),
                quantity: 2,
            },
            RecipeIngredient {
                name: "Stone Block".to_string(),
                quantity: 4,
            },
        ],
        treasure_cards: Vec::new(),
        cooldown_duration_ms: 600_000.0, // 10 minutes
        is_transmute: false,
    }
}

/// Eudora Tangletree starter quest recipe: Novice Dagger of Vigor.
pub fn starter_novice_dagger() -> CraftingRecipe {
    CraftingRecipe {
        recipe_id: "recipe_novice_dagger_vigor".to_string(),
        name: "Novice Dagger of Vigor".to_string(),
        output_item: "Novice Dagger of Vigor".to_string(),
        output_quantity: 1,
        station_required: CraftingStationKind::Basic,
        rank_required: CrafterRank::Novice,
        reagents: vec![
            RecipeIngredient {
                name: "Mist Wood".to_string(),
                quantity: 2,
            },
            RecipeIngredient {
                name: "Ore".to_string(),
                quantity: 3,
            },
        ],
        treasure_cards: Vec::new(),
        cooldown_duration_ms: 600_000.0, // 10 minutes
        is_transmute: false,
    }
}

/// Canonical Transmutation: 15 Stone Blocks -> 1 Diamond.
pub fn transmute_diamond() -> CraftingRecipe {
    CraftingRecipe {
        recipe_id: "transmute_diamond".to_string(),
        name: "Transmute Diamond".to_string(),
        output_item: "Diamond".to_string(),
        output_quantity: 1,
        station_required: CraftingStationKind::Card,
        rank_required: CrafterRank::Novice,
        reagents: vec![RecipeIngredient {
            name: "Stone Block".to_string(),
            quantity: 15,
        }],
        treasure_cards: Vec::new(),
        cooldown_duration_ms: 0.0,
        is_transmute: true,
    }
}

/// Canonical Transmutation: 15 Black Lotus -> 1 Black Pearl.
pub fn transmute_black_pearl() -> CraftingRecipe {
    CraftingRecipe {
        recipe_id: "transmute_black_pearl".to_string(),
        name: "Transmute Black Pearl".to_string(),
        output_item: "Black Pearl".to_string(),
        output_quantity: 1,
        station_required: CraftingStationKind::Card,
        rank_required: CrafterRank::Novice,
        reagents: vec![RecipeIngredient {
            name: "Black Lotus".to_string(),
            quantity: 15,
        }],
        treasure_cards: Vec::new(),
        cooldown_duration_ms: 0.0,
        is_transmute: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn setup_supervisor() -> DispatchSupervisor {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        sup
    }

    #[test]
    fn test_crafter_rank_slots_scaling() {
        assert_eq!(CrafterRank::Novice.max_crafting_slots(), 2);
        assert_eq!(CrafterRank::Initiate.max_crafting_slots(), 3);
        assert_eq!(CrafterRank::Master.max_crafting_slots(), 4);
        assert_eq!(CrafterRank::Grandmaster.max_crafting_slots(), 5);
        assert_eq!(CrafterRank::Legendary.max_crafting_slots(), 6);
        assert_eq!(CrafterRank::Promethean.max_crafting_slots(), 8);
        assert_eq!(CrafterRank::Visionary.max_crafting_slots(), 9);

        let mut orch = BazaarAndCraftingOrchestrator::new(BazaarAndCraftingConfig::default());
        assert_eq!(orch.slots().len(), 2);

        orch.set_rank(CrafterRank::Master);
        assert_eq!(orch.slots().len(), 4);
    }

    #[test]
    fn test_recipe_missing_reagents_and_transmute_detection() {
        let mut orch = BazaarAndCraftingOrchestrator::new(BazaarAndCraftingConfig::default());
        let ring_recipe = starter_novice_ring();
        orch.register_recipe(ring_recipe.clone());

        // 1. Missing reagents evaluation
        let dec1 = orch.evaluate_synthesis(&ring_recipe, CraftingStationKind::Basic, 100.0);
        assert!(matches!(
            dec1,
            CraftingSynthesisDecision::MissingReagents { .. }
        ));

        // 2. Add Cat Tail, still missing Stone Block
        orch.add_reagents("Cat Tail", 2);
        let dec2 = orch.evaluate_synthesis(&ring_recipe, CraftingStationKind::Basic, 100.0);
        if let CraftingSynthesisDecision::MissingReagents { missing } = dec2 {
            assert_eq!(missing.len(), 1);
            assert_eq!(missing[0].name, "Stone Block");
            assert_eq!(missing[0].quantity, 4);
        } else {
            panic!("Expected MissingReagents for Stone Block");
        }

        // 3. Transmute resolution test
        orch.add_reagents("Stone Block", 30);
        let diamond_recipe = transmute_diamond();
        orch.register_recipe(diamond_recipe);

        let transmute_sol = orch.find_transmute_solution("Diamond");
        assert!(transmute_sol.is_some());
        assert_eq!(transmute_sol.unwrap().recipe_id, "transmute_diamond");
    }

    #[test]
    fn test_bazaar_purchase_within_gold_reserve() {
        let orch = BazaarAndCraftingOrchestrator::new(BazaarAndCraftingConfig::default());
        let dagger = starter_novice_dagger(); // needs 2 Mist Wood, 3 Ore

        let mut listings = BTreeMap::new();
        listings.insert("Mist Wood".to_string(), (20, 50)); // 20 in stock @ 50 gold
        listings.insert("Ore".to_string(), (15, 80)); // 15 in stock @ 80 gold

        // 1. Gold below reserve (e.g. 5,000 reserve, player has 5,050): can only buy 1 Mist Wood
        let plans1 = orch.plan_bazaar_trades(5_050, Some(&dagger), &listings);
        assert_eq!(plans1.len(), 1);
        if let BazaarTransaction::BuyReagent {
            ref reagent_name,
            quantity,
            total_cost,
            ..
        } = plans1[0]
        {
            assert_eq!(reagent_name, "Mist Wood");
            assert_eq!(quantity, 1);
            assert_eq!(total_cost, 50);
        } else {
            panic!("Expected BuyReagent plan");
        }

        // 2. Ample gold (e.g. 50,000): can buy full quantities
        let plans2 = orch.plan_bazaar_trades(50_000, Some(&dagger), &listings);
        assert_eq!(plans2.len(), 2);
    }

    #[test]
    fn test_bazaar_surplus_sale_respects_gold_cap() {
        let mut orch = BazaarAndCraftingOrchestrator::new(BazaarAndCraftingConfig::default());
        // Max stockpile is 150. Add 200 Deep Mushrooms (surplus: 50)
        orch.add_reagents("Deep Mushroom", 200);

        let mut listings = BTreeMap::new();
        listings.insert("Deep Mushroom".to_string(), (50, 100)); // resale ~40 gold

        // Gold is close to cap (499,000 / 500,000). Headroom is 1,000 gold.
        // 50 * 40 = 2,000 gold revenue, which would exceed cap!
        // Expect clamped to 1,000 / 40 = 25 units.
        let plans = orch.plan_bazaar_trades(499_000, None, &listings);
        assert_eq!(plans.len(), 1);
        if let BazaarTransaction::SellSurplusReagent {
            ref reagent_name,
            quantity,
            total_revenue,
            ..
        } = plans[0]
        {
            assert_eq!(reagent_name, "Deep Mushroom");
            assert_eq!(quantity, 25);
            assert_eq!(total_revenue, 1_000);
        } else {
            panic!("Expected clamped SellSurplusReagent");
        }
    }

    #[test]
    fn test_crafting_station_slot_cooldown_lifecycle() {
        let mut orch = BazaarAndCraftingOrchestrator::new(BazaarAndCraftingConfig::default());
        let ring = starter_novice_ring();
        orch.register_recipe(ring.clone());

        orch.add_reagents("Cat Tail", 10);
        orch.add_reagents("Stone Block", 20);

        let supervisor = setup_supervisor();

        // Step 1: Craft first ring on slot 0 (cooldown: 600,000 ms)
        let r1 = orch.step(
            100.0,
            None,
            Some(&ring),
            Some(CraftingStationKind::Basic),
            &supervisor,
            true,
        );
        assert_eq!(r1.events.len(), 2); // KeyDown + KeyUp Enter
        assert_eq!(orch.stats().total_items_crafted, 1);
        assert!(!orch.slots()[0].is_free(100.0));
        assert!(orch.slots()[1].is_free(100.0));

        // Step 2: Craft second ring on slot 1
        let r2 = orch.step(
            500.0,
            None,
            Some(&ring),
            Some(CraftingStationKind::Basic),
            &supervisor,
            true,
        );
        assert_eq!(r2.events.len(), 2);
        assert_eq!(orch.stats().total_items_crafted, 2);
        assert!(!orch.slots()[1].is_free(500.0));

        // Step 3: Attempt third ring - both slots busy, returns NoSlotsAvailable
        let r3 = orch.step(
            1_000.0,
            None,
            Some(&ring),
            Some(CraftingStationKind::Basic),
            &supervisor,
            true,
        );
        assert!(r3.events.is_empty());
        assert!(matches!(
            r3.decision,
            Some(CraftingSynthesisDecision::NoSlotsAvailable { .. })
        ));
        assert_eq!(r3.phase, BazaarAndCraftingPhase::WaitingOnCooldown);
    }

    #[test]
    fn test_crown_speedup_hard_exclusion() {
        let mut orch = BazaarAndCraftingOrchestrator::new(BazaarAndCraftingConfig::default());
        let supervisor = setup_supervisor();

        // Prompt suggests speeding up cooldown using Crowns
        let r = orch.step(
            100.0,
            Some("Speed up with 50 Crowns"),
            None,
            None,
            &supervisor,
            true,
        );

        assert!(r.crown_blocked);
        assert_eq!(orch.stats().total_crown_speedups_blocked, 1);
        assert_eq!(r.events.len(), 2);
        assert_eq!(r.events[0], InputEvent::KeyDown { key_code: 0x1B }); // VK_ESCAPE
        assert_eq!(r.events[1], InputEvent::KeyUp { key_code: 0x1B });
    }
}
