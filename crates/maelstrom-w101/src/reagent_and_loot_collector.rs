//! `reagent_and_loot_collector`: World crafting reagent harvesting, wooden chest quick-loot,
//! and Crown Shop purchase exclusion guard.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Reagent & Wooden Chest Quick-Loot:
//!    Coordinates opportunistic collection of crafting reagents (Mist Wood, Cat Tail, Deep Mushroom,
//!    Ore, Red Mandrake, etc.) and Wooden Chests during world traversal without requiring complex minigames.
//! 2. Crown Shop Purchase Exclusion Guard:
//!    Per `AGENTS.md`: "Volume changes and Crown Shop purchases are excluded."
//!    Any UI prompt or window indicating a purchase using Crowns (e.g. "Buy with Crowns", "Crowns Required",
//!    "Crown Shop", "Purchase for ... Crowns") is strictly classified as a forbidden transaction.
//!    The collector enforces an immediate hard block, emits an emergency `VK_ESCAPE` (0x1B) dismiss pulse,
//!    and records an audit latch so no player Crowns are ever spent.
//! 3. Mob Hazard Safety Buffering:
//!    Detours to harvest reagents or chests are strictly gated by dynamic mob proximity. If a hostile mob
//!    patrols within the safety buffer zone (default: 15.0 units), the detour is rejected to prevent battle pulls.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.loot.collect-decide",
        inputs: &["interact-prompt", "entity-position"],
        outputs: &["input-events", "purchase-guard-verdict"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use crate::navigation_session_orchestrator::MobHazard;

/// Rarity tier for crafting reagents and world loot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ReagentRarity {
    /// Common ground spawn (e.g. Mist Wood, Deep Mushroom, Cat Tail, Stone Block, Ore).
    Common,
    /// Rare transmuted spawn or lucky bonus drop (e.g. Acorn, Nightshade, Diamond, Blood Moss, Black Lotus).
    Rare,
    /// Exotic high-level craft material (e.g. Amber, Comet Tail, Sunstone, Golden Pearl, Titanium).
    Exotic,
    /// Quick world wooden chest containing gold and low-tier treasure cards.
    WoodenChest,
}

impl ReagentRarity {
    /// Base priority score for detour routing (higher = more desirable).
    pub const fn base_priority(&self) -> u32 {
        match self {
            ReagentRarity::Common => 10,
            ReagentRarity::WoodenChest => 25,
            ReagentRarity::Rare => 60,
            ReagentRarity::Exotic => 100,
        }
    }
}

/// Classifies a reagent name string into its canonical rarity tier and priority score.
pub fn classify_reagent(name: &str) -> (ReagentRarity, u32) {
    let lower = name.to_ascii_lowercase();

    if lower.contains("wooden chest") || lower == "chest" {
        return (
            ReagentRarity::WoodenChest,
            ReagentRarity::WoodenChest.base_priority(),
        );
    }

    // Exotic reagents
    if lower.contains("amber")
        || lower.contains("comet tail")
        || lower.contains("sunstone")
        || lower.contains("golden pearl")
        || lower.contains("titanium")
        || lower.contains("braided vine")
        || lower.contains("flying sepia egg")
        || lower.contains("agave nectar")
    {
        return (ReagentRarity::Exotic, ReagentRarity::Exotic.base_priority());
    }

    // Rare bonus harvest reagents
    if lower.contains("acorn")
        || lower.contains("nightshade")
        || lower.contains("diamond")
        || lower.contains("blood moss")
        || lower.contains("black lotus")
        || lower.contains("fossil")
        || lower.contains("water lily")
        || lower.contains("grendelweed")
        || lower.contains("fire blossom")
        || lower.contains("spring")
        || lower.contains("aether")
        || lower.contains("scrap iron")
    {
        return (ReagentRarity::Rare, ReagentRarity::Rare.base_priority());
    }

    // Common standard reagents
    (ReagentRarity::Common, ReagentRarity::Common.base_priority())
}

/// Parsed category of an active world interaction prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorldInteractKind {
    /// Crafting reagent harvest (e.g. "Press X to Collect Mist Wood").
    ReagentHarvest {
        name: String,
        rarity: ReagentRarity,
        priority: u32,
    },
    /// Wooden chest quick-loot (e.g. "Press X to Open Chest").
    WoodenChestLoot,
    /// Silver chest puzzle lock (e.g. "Press X to Open Silver Chest").
    SilverChestPuzzle,
    /// NPC dialogue prompt (e.g. "Press X to Talk to Merle Ambrose").
    NpcTalk { name: String },
    /// Generic quest object interaction (e.g. "Press X to Use History Book", lever, sigil).
    QuestObjectUse { label: String },
    /// Crown Shop or paid purchase attempt: STRICTLY FORBIDDEN!
    CrownShopPurchase {
        item_name: String,
        crown_cost: Option<u32>,
    },
    /// Unclassified or unrecognized prompt text.
    Unknown { text: String },
}

/// Evaluates and parses raw OCR or UI prompt text into a classified `WorldInteractKind`.
pub fn parse_interact_prompt(prompt_text: &str) -> WorldInteractKind {
    let lower = prompt_text.to_ascii_lowercase();

    // 1. Crown Shop purchase exclusion guard (STRICTEST PRECEDENCE)
    if lower.contains("crown")
        || lower.contains("crowns")
        || lower.contains("buy with crowns")
        || lower.contains("purchase for")
        || lower.contains("crown shop")
    {
        return WorldInteractKind::CrownShopPurchase {
            item_name: prompt_text.to_string(),
            crown_cost: None,
        };
    }

    // 2. Silver Chest (requires puzzle solver)
    if lower.contains("silver chest") {
        return WorldInteractKind::SilverChestPuzzle;
    }

    // 3. Wooden Chest (instant loot)
    if lower.contains("open chest") || lower.contains("wooden chest") {
        return WorldInteractKind::WoodenChestLoot;
    }

    // 4. Reagent harvest
    if lower.contains("collect") || lower.contains("harvest") {
        // Extract reagent name (e.g. "Press X to Collect Red Mandrake" -> "Red Mandrake")
        let reagent_name = if let Some(idx) = lower.find("collect ") {
            prompt_text[idx + 8..].trim().to_string()
        } else if let Some(idx) = lower.find("harvest ") {
            prompt_text[idx + 8..].trim().to_string()
        } else {
            prompt_text.to_string()
        };

        let (rarity, priority) = classify_reagent(&reagent_name);
        return WorldInteractKind::ReagentHarvest {
            name: reagent_name,
            rarity,
            priority,
        };
    }

    // 5. NPC dialogue
    if lower.contains("talk to") || lower.contains("speak to") {
        let npc_name = if let Some(idx) = lower.find("talk to ") {
            prompt_text[idx + 8..].trim().to_string()
        } else if let Some(idx) = lower.find("speak to ") {
            prompt_text[idx + 9..].trim().to_string()
        } else {
            prompt_text.to_string()
        };

        return WorldInteractKind::NpcTalk { name: npc_name };
    }

    // 6. Quest object
    if lower.contains("use ") || lower.contains("read ") || lower.contains("examine ") {
        return WorldInteractKind::QuestObjectUse {
            label: prompt_text.to_string(),
        };
    }

    WorldInteractKind::Unknown {
        text: prompt_text.to_string(),
    }
}

/// Decision verdict returned by the Crown Shop Purchase Exclusion Guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PurchaseGuardDecision {
    /// Action is completely safe (no Crown purchase involved).
    Permitted,
    /// Crown Shop purchase detected: MUST BE HARD BLOCKED and dismissed.
    Blocked { reason: &'static str },
}

/// Configuration settings for the reagent and quick-loot collector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReagentCollectorConfig {
    /// Whether automatic reagent harvesting is enabled (default: true).
    pub auto_harvest_reagents: bool,
    /// Whether automatic wooden chest looting is enabled (default: true).
    pub auto_loot_wooden_chests: bool,
    /// Maximum 3D Euclidean distance permitted for opportunistic detours (default: 25.0).
    pub max_detour_distance: f64,
    /// Minimum distance that hostile mobs must maintain from a candidate reagent (default: 15.0).
    pub min_mob_buffer_distance: f64,
    /// Maximum interact reach distance for pressing 'X' (default: 6.0).
    pub interact_reach_distance: f64,
    /// Key code to trigger interact / collect (default: 'X' / 0x58).
    pub interact_key_code: u32,
    /// Key code to emergency dismiss Crown Shop popups (default: VK_ESCAPE / 0x1B).
    pub dismiss_key_code: u32,
    /// Action debounce interval between discrete collects (default: 300 ms).
    pub action_debounce_ms: f64,
}

impl Default for ReagentCollectorConfig {
    fn default() -> Self {
        Self {
            auto_harvest_reagents: true,
            auto_loot_wooden_chests: true,
            max_detour_distance: 25.0,
            min_mob_buffer_distance: 15.0,
            interact_reach_distance: 6.0,
            interact_key_code: 0x58, // VK_X
            dismiss_key_code: 0x1B,  // VK_ESCAPE
            action_debounce_ms: 300.0,
        }
    }
}

/// Historical harvest statistics and inventory telemetry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReagentCollectorStats {
    pub total_reagents_harvested: u32,
    pub total_wooden_chests_opened: u32,
    pub total_crown_purchases_blocked: u32,
    pub harvested_by_rarity: BTreeMap<String, u32>,
}

/// Reagent and quick-loot collector orchestrator with Crown Shop purchase exclusion guard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReagentAndLootCollector {
    config: ReagentCollectorConfig,
    stats: ReagentCollectorStats,
    last_collect_time_ms: f64,
    depleted_entities: BTreeMap<u64, f64>, // entity_id -> respawn_expiry_ms
}

impl ReagentAndLootCollector {
    /// Creates a new `ReagentAndLootCollector`.
    pub fn new(config: ReagentCollectorConfig) -> Self {
        Self {
            config,
            stats: ReagentCollectorStats::default(),
            last_collect_time_ms: -1_000.0,
            depleted_entities: BTreeMap::new(),
        }
    }

    /// Checks whether an interact prompt is permissible under Crown Shop exclusion policies.
    pub fn evaluate_purchase_guard(&mut self, kind: &WorldInteractKind) -> PurchaseGuardDecision {
        match kind {
            WorldInteractKind::CrownShopPurchase { .. } => {
                self.stats.total_crown_purchases_blocked += 1;
                PurchaseGuardDecision::Blocked {
                    reason: "Crown Shop purchase strictly excluded by AGENTS.md policy",
                }
            }
            _ => PurchaseGuardDecision::Permitted,
        }
    }

    /// Evaluates whether a candidate reagent/chest spatial position is safe and worthwhile for detour.
    pub fn evaluate_detour(
        &self,
        player_pos: (f64, f64, f64),
        candidate_pos: (f64, f64, f64),
        candidate_id: u64,
        rarity: ReagentRarity,
        hazards: &[MobHazard],
        now_ms: f64,
    ) -> bool {
        // 1. Check if entity was recently depleted and is awaiting respawn
        if let Some(&expiry) = self.depleted_entities.get(&candidate_id) {
            if now_ms < expiry {
                return false;
            }
        }

        // 2. Distance check
        let dx = candidate_pos.0 - player_pos.0;
        let dy = candidate_pos.1 - player_pos.1;
        let dz = candidate_pos.2 - player_pos.2;
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();

        if dist > self.config.max_detour_distance {
            return false;
        }

        // 3. Mob buffer safety check: ensure no active mob hazard is camping on or near the candidate
        for hazard in hazards {
            let hdx = candidate_pos.0 - hazard.x;
            let hdy = candidate_pos.1 - hazard.y;
            let h_dist = (hdx * hdx + hdy * hdy).sqrt();

            if h_dist < self.config.min_mob_buffer_distance {
                return false; // Mob hazard is too close to safe harvest path
            }
        }

        // 4. Feature toggle check
        match rarity {
            ReagentRarity::WoodenChest => self.config.auto_loot_wooden_chests,
            _ => self.config.auto_harvest_reagents,
        }
    }

    /// Generates input events to collect or loot an active in-range prompt.
    /// If a Crown Shop purchase dialog is detected, dispatches an emergency Escape pulse to dismiss it.
    pub fn handle_interact_prompt(
        &mut self,
        prompt_text: &str,
        now_ms: f64,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> (Option<WorldInteractKind>, Vec<InputEvent>) {
        let mut events = Vec::new();
        let kind = parse_interact_prompt(prompt_text);

        // Crown Shop Purchase Exclusion Guard
        if let PurchaseGuardDecision::Blocked { .. } = self.evaluate_purchase_guard(&kind) {
            // Immediately dismiss Crown Shop dialog with VK_ESCAPE
            let dismiss_key = self.config.dismiss_key_code;
            events.push(InputEvent::KeyDown {
                key_code: dismiss_key,
            });
            events.push(InputEvent::KeyUp {
                key_code: dismiss_key,
            });
            return (Some(kind), events);
        }

        // Supervisory check
        if !supervisor.may_dispatch(verified, false) {
            return (Some(kind), events);
        }

        // Debounce check
        if (now_ms - self.last_collect_time_ms) < self.config.action_debounce_ms {
            return (Some(kind), events);
        }

        match &kind {
            WorldInteractKind::ReagentHarvest { name, rarity, .. } => {
                let key = self.config.interact_key_code;
                events.push(InputEvent::KeyDown { key_code: key });
                events.push(InputEvent::KeyUp { key_code: key });
                self.last_collect_time_ms = now_ms;
                self.stats.total_reagents_harvested += 1;

                let rarity_str = alloc::format!("{:?}", rarity);
                *self
                    .stats
                    .harvested_by_rarity
                    .entry(rarity_str)
                    .or_insert(0) += 1;
                let _ = name; // Audited in telemetry
            }
            WorldInteractKind::WoodenChestLoot => {
                let key = self.config.interact_key_code;
                events.push(InputEvent::KeyDown { key_code: key });
                events.push(InputEvent::KeyUp { key_code: key });
                self.last_collect_time_ms = now_ms;
                self.stats.total_wooden_chests_opened += 1;
            }
            _ => {
                // Other interaction kinds (NPC dialog, Silver Chest) are handled by their specialized orchestrators
            }
        }

        (Some(kind), events)
    }

    /// Marks an entity ID as depleted and sets its respawn cooldown timestamp.
    pub fn mark_entity_depleted(&mut self, entity_id: u64, cooldown_ms: f64, now_ms: f64) {
        self.depleted_entities
            .insert(entity_id, now_ms + cooldown_ms);
    }

    /// Prunes expired depleted entities.
    pub fn prune_expired_depletions(&mut self, now_ms: f64) {
        self.depleted_entities
            .retain(|_, &mut expiry| now_ms < expiry);
    }

    #[inline]
    pub fn config(&self) -> &ReagentCollectorConfig {
        &self.config
    }

    #[inline]
    pub fn config_mut(&mut self) -> &mut ReagentCollectorConfig {
        &mut self.config
    }

    #[inline]
    pub fn stats(&self) -> &ReagentCollectorStats {
        &self.stats
    }

    #[inline]
    pub fn total_reagents_harvested(&self) -> u32 {
        self.stats.total_reagents_harvested
    }

    #[inline]
    pub fn total_wooden_chests_opened(&self) -> u32 {
        self.stats.total_wooden_chests_opened
    }

    #[inline]
    pub fn total_crown_purchases_blocked(&self) -> u32 {
        self.stats.total_crown_purchases_blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    #[test]
    fn test_classify_reagents() {
        assert_eq!(classify_reagent("Mist Wood").0, ReagentRarity::Common);
        assert_eq!(classify_reagent("Acorn").0, ReagentRarity::Rare);
        assert_eq!(classify_reagent("Red Mandrake").0, ReagentRarity::Common);
        assert_eq!(classify_reagent("Blood Moss").0, ReagentRarity::Rare);
        assert_eq!(classify_reagent("Amber").0, ReagentRarity::Exotic);
        assert_eq!(
            classify_reagent("Wooden Chest").0,
            ReagentRarity::WoodenChest
        );
    }

    #[test]
    fn test_crown_shop_purchase_prompt_is_strictly_blocked_and_escaped() {
        let config = ReagentCollectorConfig::default();
        let mut collector = ReagentAndLootCollector::new(config);

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Prompt offering a Crown purchase
        let prompt = "Buy with Crowns (150 Crowns)";
        let (kind, events) = collector.handle_interact_prompt(prompt, 100.0, &supervisor, true);

        assert!(matches!(
            kind,
            Some(WorldInteractKind::CrownShopPurchase { .. })
        ));
        assert_eq!(collector.total_crown_purchases_blocked(), 1);

        // Must dispatch VK_ESCAPE (0x1B) to close/dismiss the Crown Shop prompt
        assert!(events.contains(&InputEvent::KeyDown { key_code: 0x1B }));
        assert!(events.contains(&InputEvent::KeyUp { key_code: 0x1B }));
        // Must NOT emit 'X' interact key
        assert!(!events.contains(&InputEvent::KeyDown { key_code: 0x58 }));
    }

    #[test]
    fn test_reagent_harvest_and_wooden_chest_loot() {
        let config = ReagentCollectorConfig::default();
        let mut collector = ReagentAndLootCollector::new(config);

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // 1. Reagent harvest
        let prompt_reagent = "Press X to Collect Deep Mushroom";
        let (kind, events) =
            collector.handle_interact_prompt(prompt_reagent, 100.0, &supervisor, true);
        assert!(matches!(
            kind,
            Some(WorldInteractKind::ReagentHarvest { .. })
        ));
        assert_eq!(collector.total_reagents_harvested(), 1);
        assert!(events.contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // 2. Wooden Chest loot (at 500ms > debounce)
        let prompt_chest = "Press X to Open Chest";
        let (kind_chest, events_chest) =
            collector.handle_interact_prompt(prompt_chest, 500.0, &supervisor, true);
        assert!(matches!(
            kind_chest,
            Some(WorldInteractKind::WoodenChestLoot)
        ));
        assert_eq!(collector.total_wooden_chests_opened(), 1);
        assert!(events_chest.contains(&InputEvent::KeyDown { key_code: 0x58 }));
    }

    #[test]
    fn test_mob_buffer_safety_rejects_unsafe_detour() {
        let config = ReagentCollectorConfig::default();
        let collector = ReagentAndLootCollector::new(config);

        let player_pos = (0.0, 0.0, 0.0);
        let reagent_pos = (10.0, 0.0, 0.0); // Within 25.0 max distance

        // Hostile mob camping 3.0 units from reagent (danger zone < 15.0 buffer)
        let hazards = vec![MobHazard {
            x: 12.0,
            y: 2.0,
            radius: 5.0,
        }];

        let safe = collector.evaluate_detour(
            player_pos,
            reagent_pos,
            101,
            ReagentRarity::Common,
            &hazards,
            0.0,
        );
        assert!(
            !safe,
            "Reagent detour must be rejected due to camping mob hazard"
        );

        // Safe mob distant from reagent
        let distant_hazards = vec![MobHazard {
            x: 50.0,
            y: 50.0,
            radius: 5.0,
        }];
        let safe_distant = collector.evaluate_detour(
            player_pos,
            reagent_pos,
            101,
            ReagentRarity::Common,
            &distant_hazards,
            0.0,
        );
        assert!(
            safe_distant,
            "Reagent detour should be approved when mobs are far"
        );
    }

    #[test]
    fn test_depleted_entity_respawn_cooldown() {
        let config = ReagentCollectorConfig::default();
        let mut collector = ReagentAndLootCollector::new(config);

        let player_pos = (0.0, 0.0, 0.0);
        let reagent_pos = (10.0, 0.0, 0.0);
        let entity_id = 42;

        assert!(collector.evaluate_detour(
            player_pos,
            reagent_pos,
            entity_id,
            ReagentRarity::Common,
            &[],
            0.0
        ));

        // Mark depleted for 60s (until 60,000ms)
        collector.mark_entity_depleted(entity_id, 60_000.0, 0.0);
        assert!(!collector.evaluate_detour(
            player_pos,
            reagent_pos,
            entity_id,
            ReagentRarity::Common,
            &[],
            30_000.0
        ));

        // After cooldown expires
        assert!(collector.evaluate_detour(
            player_pos,
            reagent_pos,
            entity_id,
            ReagentRarity::Common,
            &[],
            65_000.0
        ));
    }
}
