//! `side_activity_conductor`: Energy, Gardening, Pet Pavilion, and Crafting/Bazaar Side-Conductor.
//!
//! Bridges `GardeningSessionOrchestrator`, `PetPavilionOrchestrator` (`SnackFeedingPolicy`),
//! and `BazaarAndCraftingOrchestrator` behind a single stateless JSON-friendly arbiter:
//! 1. Hard Crown Shop / Cooldown Speedup / Energy Elixir exclusion (`AbortCrownPrompt` -> `ESCAPE`).
//! 2. Zero-energy Mature/Elder garden harvests + energy-cap AoE pest/need maintenance (preserving Pixies).
//! 3. Crafting slot cooldown readiness, Card-Station reagent transmutation, and Bazaar reagent trades
//!    within strict gold-reserve floors and gold-cap ceilings.
//! 4. Safe-hub Pet Pavilion Dance Game energy sink with strict `SnackFeedingPolicy.authorized` gating
//!    (`false` by default in unattended mode per `AGENTS.md`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.activity.side-arbitrate",
        inputs: &["activity-context"],
        outputs: &["activity-decision"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Resources,
            maelstrom_core::data_service::DataTopic::Intent,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::bazaar_and_crafting_orchestrator::{
    BazaarAndCraftingConfig, BazaarAndCraftingOrchestrator, BazaarTransaction, CrafterRank,
    CraftingRecipe, CraftingStationKind, CraftingSynthesisDecision,
};
use crate::combat_turn_evaluator::MagicSchool;
use crate::gardening_session_orchestrator::{
    GardenPlant, GardeningActionProposal, GardeningConfig, GardeningSessionOrchestrator,
};
use crate::minigame_domain::{
    evaluate_dance_game_exit, PetAgeBracket, PetGameExitDecision, PetGameGoal, PetPavilionMiniGame,
};
use crate::pet_pavilion_orchestrator::{PetSnack, SnackFeedingPolicy};

/// The W101 pack's `autopilot_policy.side_activity_energy_ratio` (`combat_policy.json`), the one
/// home of this number. Closed at 2.0 if the pack fails to parse: a ratio never reaches it, so no
/// side activity starts on a guessed trigger.
fn default_energy_trigger() -> f64 {
    crate::quest_combat_autopilot::pack_autopilot("side_activity_energy_ratio", 2.0)
}

fn default_max_energy() -> u32 {
    100
}

/// The W101 pack's gardening reserve (`gardening_and_bazaar_catalog.json`), read through
/// [`GardeningPolicy`](crate::gardening_session_orchestrator::GardeningPolicy), whose fail-closed
/// reserve is unreachable, so nothing is spent if the pack fails to parse.
fn default_min_energy_reserve() -> u32 {
    crate::gardening_session_orchestrator::GardeningPolicy::default().min_energy_reserve
}

fn default_max_gold() -> u32 {
    300_000
}

/// The W101 pack's bazaar gold reserve, read through [`BazaarPolicy`], whose fail-closed
/// reserve is unreachable, so nothing is bought.
///
/// [`BazaarPolicy`]: crate::bazaar_and_crafting_orchestrator::BazaarPolicy
fn default_min_gold_reserve() -> u32 {
    crate::bazaar_and_crafting_orchestrator::BazaarPolicy::default().min_gold_reserve
}

/// Farming harvest lifecycle strategy for synced garden patches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GardenHarvestStrategy {
    /// Grow crops to Elder, Harvest All, and re-seed (`Couch Potatoes`, `Evil Magma Peas`).
    FullElderReSeed,
    /// Infinite Mature loop: harvest Mature, intentionally withhold needs when
    /// `canary_progress_to_elder >= 0.80` to trigger `Wilting`, then tend needs (never `Revive`)
    /// to reset back to `Young` (`Ultra King Parsley`).
    WiltReviveInfiniteMature,
}

impl Default for GardenHarvestStrategy {
    fn default() -> Self {
        Self::FullElderReSeed
    }
}

/// Complete snapshot fed into `SideActivityConductor::evaluate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideActivityContext {
    /// A request that leaves this out is not safe.
    #[serde(default)]
    pub is_safe_from_mobs: bool,
    pub in_dungeon_instance: bool,
    pub in_combat: bool,
    pub active_ui_prompt_text: Option<String>,
    pub current_energy: u32,
    #[serde(default = "default_max_energy")]
    pub max_energy: u32,
    #[serde(default = "default_energy_trigger")]
    pub energy_cap_ratio_trigger: f64,
    #[serde(default = "default_min_energy_reserve")]
    pub min_energy_reserve: u32,
    pub current_gold: u32,
    #[serde(default = "default_max_gold")]
    pub max_gold: u32,
    #[serde(default = "default_min_gold_reserve")]
    pub min_gold_reserve: u32,

    // Gardening inputs
    pub garden_plants: Vec<GardenPlant>,
    pub empty_garden_plots: u32,
    pub replant_seed_name: Option<String>,
    pub harvest_strategy: GardenHarvestStrategy,
    /// Pixel-fill / progress ratio to Elder (`0.0..=1.0`) from the designated synced canary plant.
    pub canary_progress_to_elder: Option<f64>,
    /// Confidence score (`0.0..=1.0`) for the canary reading; `< 0.90` in `WiltReviveInfiniteMature` aborts safely.
    pub canary_confidence: Option<f64>,
    /// Minimum energy required to tend the full garden atomically (prevents half-tended wilt desync).
    pub min_full_garden_energy: u32,
    /// When `true`, skip porting `HOME` completely so crops remain frozen (e.g. before Double Gardening).
    pub freeze_for_double_gardening: bool,
    /// When `true`, abort porting `HOME` when `current_energy < min_full_garden_energy` instead of wasting a load tick.
    pub pause_house_visits_when_low_energy: bool,

    // Crafting & Bazaar inputs
    pub crafter_rank: CrafterRank,
    pub crafting_slots_ready: bool,
    pub current_station: Option<CraftingStationKind>,
    pub target_recipe: Option<CraftingRecipe>,
    pub known_transmutes: Vec<CraftingRecipe>,
    pub reagent_inventory: BTreeMap<String, u32>,
    pub tc_inventory: BTreeMap<String, u32>,
    pub bazaar_listings: BTreeMap<String, (u32, u32)>,

    // Pet Pavilion inputs
    pub pet_training_enabled: bool,
    pub preferred_pet_game: Option<PetPavilionMiniGame>,
    pub pet_age: PetAgeBracket,
    pub pet_school: MagicSchool,
    pub favorite_snack_class: String,
    /// Strictly defaults to `authorized: false` per `AGENTS.md`.
    pub snack_feeding_policy: SnackFeedingPolicy,
    pub available_snacks: Vec<PetSnack>,
    pub dance_rounds_completed: Option<u32>,
    pub dance_goal: PetGameGoal,
}

impl Default for SideActivityContext {
    fn default() -> Self {
        Self {
            is_safe_from_mobs: true,
            in_dungeon_instance: false,
            in_combat: false,
            active_ui_prompt_text: None,
            current_energy: 90,
            max_energy: 100,
            energy_cap_ratio_trigger: default_energy_trigger(),
            min_energy_reserve: default_min_energy_reserve(),
            current_gold: 50_000,
            max_gold: 300_000,
            min_gold_reserve: default_min_gold_reserve(),
            garden_plants: Vec::new(),
            empty_garden_plots: 0,
            replant_seed_name: None,
            harvest_strategy: GardenHarvestStrategy::FullElderReSeed,
            canary_progress_to_elder: None,
            canary_confidence: None,
            min_full_garden_energy: 0,
            freeze_for_double_gardening: false,
            pause_house_visits_when_low_energy: false,
            crafter_rank: CrafterRank::Novice,
            crafting_slots_ready: true,
            current_station: None,
            target_recipe: None,
            known_transmutes: Vec::new(),
            reagent_inventory: BTreeMap::new(),
            tc_inventory: BTreeMap::new(),
            bazaar_listings: BTreeMap::new(),
            pet_training_enabled: false,
            preferred_pet_game: None,
            pet_age: PetAgeBracket::Baby,
            pet_school: MagicSchool::Fire,
            favorite_snack_class: "Fruit".to_string(),
            snack_feeding_policy: SnackFeedingPolicy::default(),
            available_snacks: Vec::new(),
            dance_rounds_completed: None,
            dance_goal: PetGameGoal::MaxPetXp,
        }
    }
}

/// Concrete bounded side-activity action returned by `SideActivityConductor::evaluate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SideActivityAction {
    /// Immediate Crown Shop / Crowns speedup / Energy Elixir dismiss guard (`VK_ESCAPE`).
    AbortCrownPrompt {
        dismiss_key: String,
        detected_prompt: String,
    },
    /// Execute a zero-energy harvest or energy-budgeted AoE/single garden spell at Home.
    ExecuteGardenCare {
        target_zone: String,
        proposal: GardeningActionProposal,
    },
    /// Replant empty soil plots at Home after harvesting Elder crops when seed reserves allow.
    ExecuteGardenReplant {
        target_zone: String,
        seed_name: String,
        empty_plots: u32,
    },
    /// Keep house unloaded on the visit-driven clock (Double Gardening freeze or insufficient full-care energy).
    DeferGardenVisit { reason: String },
    /// Abort garden tendency when canary bar confidence `< 0.90` on a Wilt-Revive farm.
    AbortUnreliableGardenCanary { reason: String, confidence: f64 },
    /// Synthesize a ready crafting recipe at the matching crafting station.
    ExecuteCraftingSynthesis {
        station: CraftingStationKind,
        recipe_id: String,
        slot_id: u8,
    },
    /// Transmute abundant base reagents into a missing rare reagent at a Card Crafting Station.
    ExecuteCardStationTransmute {
        transmute_recipe_id: String,
        output_reagent: String,
    },
    /// Buy missing recipe reagents (preserving `min_gold_reserve`) or sell surplus stockpiles at the Bazaar.
    ExecuteBazaarReagentTrades {
        target_zone: String,
        transactions: Vec<BazaarTransaction>,
    },
    /// Train equipped pet at the Pet Pavilion Dance Game with policy-gated snack selection.
    ExecutePetPavilionTraining {
        target_zone: String,
        energy_cost: u32,
        exit_after_current_round: bool,
        snack_feeding_authorized: bool,
        selected_snack_name: Option<String>,
        expected_snack_xp: u32,
    },
    /// No side activity warranted right now; continue mainline questing or idle.
    IdleNone,
}

/// Decision envelope emitted by `SideActivityConductor::evaluate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SideActivityDecision {
    pub action: SideActivityAction,
    pub rationale: String,
}

/// Stateless side-activity coordinator.
pub struct SideActivityConductor;

impl SideActivityConductor {
    pub fn evaluate(ctx: &SideActivityContext) -> SideActivityDecision {
        // 1. Unconditional Crown Shop / Cooldown Speedup / Energy Elixir Exclusion Guard (`AGENTS.md`)
        if let Some(ref prompt) = ctx.active_ui_prompt_text {
            let lower = prompt.to_ascii_lowercase();
            if lower.contains("crown")
                || lower.contains("speed up")
                || lower.contains("energy elixir")
                || lower.contains("buy with crowns")
            {
                return SideActivityDecision {
                    action: SideActivityAction::AbortCrownPrompt {
                        dismiss_key: "ESCAPE".to_string(),
                        detected_prompt: prompt.clone(),
                    },
                    rationale: format!(
                        "Crown Shop / Crowns prompt '{}' detected -> hard block + ESCAPE dismiss",
                        prompt
                    ),
                };
            }
        }

        // 2. Never interrupt active combat, dungeons, or unsafe mob streets.
        if ctx.in_combat || ctx.in_dungeon_instance || !ctx.is_safe_from_mobs {
            return SideActivityDecision {
                action: SideActivityAction::IdleNone,
                rationale: "Outside safe hub or inside dungeon/combat; side activities deferred"
                    .to_string(),
            };
        }

        let energy_ratio = if ctx.max_energy > 0 {
            (ctx.current_energy as f64 / ctx.max_energy as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let energy_near_cap = energy_ratio >= ctx.energy_cap_ratio_trigger;

        // 3. Visit-Driven Simulation Clock & Gardening Orchestrator:
        //    - Freeze house visits when waiting on Double Gardening (`freeze_for_double_gardening`).
        //    - In `WiltReviveInfiniteMature` (UKP 68-plot), fail-closed if canary confidence < 0.90,
        //      harvest Mature, intentionally skip needs when progress_to_elder >= 0.80 so plots wilt,
        //      and tend needs (NEVER Revive) once `Wilting` resets progress back to Young.
        if ctx.freeze_for_double_gardening {
            return SideActivityDecision {
                action: SideActivityAction::DeferGardenVisit {
                    reason: "Double Gardening freeze active: holding house visits to preserve progress".to_string(),
                },
                rationale: "Skipping HOME port so visit-driven clock keeps crops frozen for Double Gardening".to_string(),
            };
        }

        if ctx.harvest_strategy == GardenHarvestStrategy::WiltReviveInfiniteMature {
            if let Some(conf) = ctx.canary_confidence {
                if conf < 0.90 {
                    return SideActivityDecision {
                        action: SideActivityAction::AbortUnreliableGardenCanary {
                            reason: format!(
                                "Canary tooltip confidence {:.2} < 0.90; aborting to avoid Elder push",
                                conf
                            ),
                            confidence: conf,
                        },
                        rationale: "Wilt-Revive fail-closed safety: aborting garden tending on low canary confidence".to_string(),
                    };
                }
            }
        }

        if !ctx.garden_plants.is_empty() {
            let mut g_cfg = GardeningConfig::default();
            g_cfg.policy.min_energy_reserve = ctx.min_energy_reserve;
            let mut g_orch = GardeningSessionOrchestrator::new(g_cfg);
            let mut has_urgent_care = false;
            let mut any_wilting = false;
            for p in &ctx.garden_plants {
                if matches!(
                    p.stage,
                    crate::gardening_session_orchestrator::PlantGrowthStage::Wilting
                ) {
                    any_wilting = true;
                }
                if p.has_harmful_pest()
                    || matches!(
                        p.stage,
                        crate::gardening_session_orchestrator::PlantGrowthStage::Wilting
                            | crate::gardening_session_orchestrator::PlantGrowthStage::Dead
                    )
                {
                    has_urgent_care = true;
                }
                g_orch.upsert_plant(p.clone());
            }

            let skip_needs_for_pre_elder_wilt = ctx.harvest_strategy
                == GardenHarvestStrategy::WiltReviveInfiniteMature
                && !any_wilting
                && ctx
                    .canary_progress_to_elder
                    .map_or(false, |prog| prog >= 0.80);

            let proposal = g_orch.plan_next_action(ctx.current_energy);
            match proposal {
                GardeningActionProposal::HarvestPlant { is_elder, .. } => {
                    return SideActivityDecision {
                        action: SideActivityAction::ExecuteGardenCare {
                            target_zone: "HOME".to_string(),
                            proposal,
                        },
                        rationale: format!(
                            "Zero-energy {} crop harvest available at Home garden",
                            if is_elder { "Elder" } else { "Mature" }
                        ),
                    };
                }
                GardeningActionProposal::RevivePlant { .. }
                    if ctx.harvest_strategy == GardenHarvestStrategy::WiltReviveInfiniteMature =>
                {
                    // On Wilt-Revive farms, never cast Revive spell; cast Large Area needs spells when Wilting!
                }
                GardeningActionProposal::RevivePlant { .. }
                | GardeningActionProposal::CastPestSpell { .. }
                | GardeningActionProposal::CastNeedSpell { .. }
                    if skip_needs_for_pre_elder_wilt =>
                {
                    return SideActivityDecision {
                        action: SideActivityAction::DeferGardenVisit {
                            reason: "Wilt-Revive cutoff (>=80% to Elder): withholding needs spells so patch wilts cleanly".to_string(),
                        },
                        rationale: "Skipping needs spells above 80% Elder threshold to preserve infinite Mature UKP loop".to_string(),
                    };
                }
                GardeningActionProposal::CastPestSpell { .. }
                | GardeningActionProposal::CastNeedSpell { .. }
                    if ctx.pause_house_visits_when_low_energy
                        && ctx.min_full_garden_energy > 0
                        && ctx.current_energy < ctx.min_full_garden_energy =>
                {
                    return SideActivityDecision {
                        action: SideActivityAction::DeferGardenVisit {
                            reason: format!(
                                "All-or-nothing energy gate ({}/{}): deferring Home visit so patch does not desync",
                                ctx.current_energy, ctx.min_full_garden_energy
                            ),
                        },
                        rationale: "Preventing half-tended wilt desync by waiting for full care energy".to_string(),
                    };
                }
                GardeningActionProposal::RevivePlant { .. }
                | GardeningActionProposal::CastPestSpell { .. }
                | GardeningActionProposal::CastNeedSpell { .. }
                    if energy_near_cap || has_urgent_care =>
                {
                    return SideActivityDecision {
                        action: SideActivityAction::ExecuteGardenCare {
                            target_zone: "HOME".to_string(),
                            proposal,
                        },
                        rationale: format!(
                            "Gardening care triggered (energy={}/{}, urgent={}, wilting={})",
                            ctx.current_energy, ctx.max_energy, has_urgent_care, any_wilting
                        ),
                    };
                }
                _ => {}
            }
        }

        if ctx.empty_garden_plots > 0 {
            if let Some(ref seed_name) = ctx.replant_seed_name {
                if !seed_name.trim().is_empty()
                    && (energy_near_cap || !ctx.garden_plants.is_empty())
                {
                    return SideActivityDecision {
                        action: SideActivityAction::ExecuteGardenReplant {
                            target_zone: "HOME".to_string(),
                            seed_name: seed_name.clone(),
                            empty_plots: ctx.empty_garden_plots,
                        },
                        rationale: format!(
                            "Garden replant queued for {} empty plot(s) with '{}'",
                            ctx.empty_garden_plots, seed_name
                        ),
                    };
                }
            }
        }

        // 4. Crafting Synthesis, Card-Station Transmutation, & Bazaar Reagent Procurement/Liquidation
        if ctx.crafting_slots_ready
            || ctx.target_recipe.is_some()
            || !ctx.reagent_inventory.is_empty()
        {
            let mut b_cfg = BazaarAndCraftingConfig {
                rank: ctx.crafter_rank,
                ..Default::default()
            };
            b_cfg.policy.min_gold_reserve = ctx.min_gold_reserve;
            b_cfg.policy.max_gold_cap = ctx.max_gold;

            let mut c_orch = BazaarAndCraftingOrchestrator::new(b_cfg);
            for (name, &qty) in &ctx.reagent_inventory {
                c_orch.set_reagent_count(name, qty);
            }
            for (tc_name, &qty) in &ctx.tc_inventory {
                c_orch.set_tc_count(tc_name, qty);
            }
            for tr in &ctx.known_transmutes {
                c_orch.register_recipe(tr.clone());
            }

            if let Some(ref recipe) = ctx.target_recipe {
                c_orch.register_recipe(recipe.clone());
                let station = ctx.current_station.unwrap_or(recipe.station_required);
                if ctx.crafting_slots_ready {
                    match c_orch.evaluate_synthesis(recipe, station, 1_000.0) {
                        CraftingSynthesisDecision::ReadyToSynthesize { recipe_id, slot_id } => {
                            return SideActivityDecision {
                                action: SideActivityAction::ExecuteCraftingSynthesis {
                                    station,
                                    recipe_id: recipe_id.clone(),
                                    slot_id,
                                },
                                rationale: format!(
                                    "All ingredients verified for '{}' on slot {} -> synthesizing",
                                    recipe_id, slot_id
                                ),
                            };
                        }
                        CraftingSynthesisDecision::MissingReagents { missing } => {
                            for req in &missing {
                                if let Some(transmute) = c_orch.find_transmute_solution(&req.name) {
                                    return SideActivityDecision {
                                        action: SideActivityAction::ExecuteCardStationTransmute {
                                            transmute_recipe_id: transmute.recipe_id.clone(),
                                            output_reagent: transmute.output_item.clone(),
                                        },
                                        rationale: format!(
                                            "Missing rare reagent '{}' solvable via Card Station transmutation '{}'",
                                            req.name, transmute.recipe_id
                                        ),
                                    };
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            let trades = c_orch.plan_bazaar_trades(
                ctx.current_gold,
                ctx.target_recipe.as_ref(),
                &ctx.bazaar_listings,
            );
            if !trades.is_empty() {
                return SideActivityDecision {
                    action: SideActivityAction::ExecuteBazaarReagentTrades {
                        target_zone: "BAZAAR".to_string(),
                        transactions: trades.clone(),
                    },
                    rationale: format!(
                        "Planned {} bounded Bazaar reagent trade(s) within gold reserve/cap",
                        trades.len()
                    ),
                };
            }
        }

        // 5. Pet Pavilion Energy-Cap Training + Strict `SnackFeedingPolicy.authorized` Gate
        if ctx.pet_training_enabled {
            let energy_cost = ctx.pet_age.energy_cost();
            let usable_energy = ctx.current_energy.saturating_sub(ctx.min_energy_reserve);
            if energy_near_cap && usable_energy >= energy_cost {
                let exit_now = ctx
                    .dance_rounds_completed
                    .map(|r| {
                        matches!(
                            evaluate_dance_game_exit(r, ctx.dance_goal),
                            PetGameExitDecision::ExitImmediately { .. }
                        )
                    })
                    .unwrap_or(false);

                let (selected_snack_name, expected_snack_xp) =
                    if ctx.snack_feeding_policy.authorized {
                        select_authorized_snack(
                            &ctx.available_snacks,
                            ctx.pet_school,
                            &ctx.favorite_snack_class,
                            &ctx.snack_feeding_policy,
                        )
                    } else {
                        (None, 0)
                    };

                return SideActivityDecision {
                    action: SideActivityAction::ExecutePetPavilionTraining {
                        target_zone: "PET_PAVILION".to_string(),
                        energy_cost,
                        exit_after_current_round: exit_now,
                        snack_feeding_authorized: ctx.snack_feeding_policy.authorized,
                        selected_snack_name,
                        expected_snack_xp,
                    },
                    rationale: format!(
                        "Energy {:.0}% >= {:.0}% cap trigger -> Pet Pavilion training (cost={}, snack_auth={})",
                        energy_ratio * 100.0,
                        ctx.energy_cap_ratio_trigger * 100.0,
                        energy_cost,
                        ctx.snack_feeding_policy.authorized
                    ),
                };
            }
        }

        SideActivityDecision {
            action: SideActivityAction::IdleNone,
            rationale: "No garden, crafting, Bazaar, or energy-cap pet training actions due"
                .to_string(),
        }
    }
}

fn select_authorized_snack(
    snacks: &[PetSnack],
    pet_school: MagicSchool,
    favorite_class: &str,
    policy: &SnackFeedingPolicy,
) -> (Option<String>, u32) {
    if !policy.authorized {
        return (None, 0);
    }
    let mut best: Option<(&PetSnack, u32)> = None;
    for snack in snacks {
        if snack.quantity <= policy.reserve_count {
            continue;
        }
        if snack.rank > policy.max_snack_rank {
            continue;
        }
        if !policy.allow_mega_snacks && (snack.rank >= 8 || snack.base_xp >= 25) {
            continue;
        }
        let xp = snack.total_xp(pet_school, favorite_class);
        if best.map_or(true, |(_, best_xp)| xp > best_xp) {
            best = Some((snack, xp));
        }
    }
    match best {
        Some((s, xp)) => (Some(s.name.clone()), xp),
        None => (None, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reality: every reserve and trigger in the default context is the W101 pack's own
    /// number, read from the pack file, not a second copy kept here.
    #[test]
    fn default_context_reads_its_reserves_and_trigger_from_the_pack() {
        let ctx = SideActivityContext::default();
        let garden = crate::gardening_session_orchestrator::PACK_GARDEN_BAZAAR_CATALOG;
        let combat = crate::combat_turn_evaluator::PACK_COMBAT_POLICY;
        assert_eq!(
            f64::from(ctx.min_energy_reserve),
            maelstrom_core::policy_tables::PackPolicy::parse(garden, "/gardening_policy")
                .expect("pack parses")
                .number("min_energy_reserve")
                .expect("pack key")
        );
        assert_eq!(
            f64::from(ctx.min_gold_reserve),
            maelstrom_core::policy_tables::PackPolicy::parse(garden, "/bazaar_policy")
                .expect("pack parses")
                .number("min_gold_reserve")
                .expect("pack key")
        );
        assert_eq!(
            ctx.energy_cap_ratio_trigger,
            maelstrom_core::policy_tables::PackPolicy::parse(combat, "/autopilot_policy")
                .expect("pack parses")
                .number("side_activity_energy_ratio")
                .expect("pack key")
        );
    }

    #[test]
    fn an_omitted_safety_flag_does_not_read_as_safe() {
        let omitted: SideActivityContext = serde_json::from_str("{}").expect("json");
        assert!(!omitted.is_safe_from_mobs);
        let stated: SideActivityContext =
            serde_json::from_str(r#"{"is_safe_from_mobs":true}"#).expect("json");
        assert!(stated.is_safe_from_mobs);
    }
}
