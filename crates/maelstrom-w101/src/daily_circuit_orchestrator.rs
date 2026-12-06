//! `daily_circuit_orchestrator`: Multi-wizard daily account circuit, UKP Wilt-Revive scheduler,
//! Blacksmith's Fjord / crafting harvest, Shared Bank Amber consolidation, and pre-logout
//! Energy gear enforcement.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Visit-Driven Simulation Clock Guard: Wizard101 gardens only evaluate growth and needs
//!    when a wizard loads into the house. Never schedule `PortHomeAndAlign` if
//!    `freeze_for_double_gardening` is set, or if `current_energy < min_full_garden_energy`
//!    while needs tending could be triggered.
//! 2. Wilt-Revive Canary Safety Gate: In `WiltReviveInfiniteMature`, abort before casting any need
//!    spell when `canary_confidence < 0.90`. Once `canary_progress_to_elder >= 0.80`, harvest
//!    `Mature` only and withhold needs until wilting begins, then tend needs (never `Revive`).
//! 3. Pre-Logout Energy Gear Invariant: Before switching wizards or finishing a sweep, equip the
//!    wizard's saved Energy gear set whenever `has_energy_gear_set && !is_energy_gear_equipped`.
//! 4. Unconditional Crown Shop Rejection: Any detected Crown Shop / Elixir / Speedup prompt emits
//!    an immediate `AbortCrownPrompt` (`VK_ESCAPE` / 0x1B) and halts spending.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.account.daily-circuit-plan",
        inputs: &["wizard-profiles", "circuit-policy"],
        outputs: &["circuit-plan"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Intent,
            maelstrom_core::data_service::DataTopic::Resources,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::combat_turn_evaluator::MagicSchool;
use crate::side_activity_conductor::GardenHarvestStrategy;

fn default_wilt_threshold() -> f64 {
    0.80
}

fn default_canary_confidence_min() -> f64 {
    0.90
}

fn default_max_wizards_per_sweep() -> usize {
    7
}

fn default_scheduler_interval_minutes() -> u32 {
    240
}

fn default_amber_reserve_per_wizard() -> u32 {
    5
}

fn default_true() -> bool {
    true
}

fn default_max_energy() -> u32 {
    100
}

/// Policy knobs controlling the multi-wizard account daily circuit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyCircuitPolicy {
    /// Maximum wizard slots evaluated in a single sweep (default 7).
    #[serde(default = "default_max_wizards_per_sweep")]
    pub max_wizards_per_sweep: usize,
    /// Progress-to-Elder ratio at or above which Wilt-Revive intentionally withholds needs (`0.80`).
    #[serde(default = "default_wilt_threshold")]
    pub wilt_elder_threshold: f64,
    /// Minimum canary reader confidence required before acting on a garden (`0.90`).
    #[serde(default = "default_canary_confidence_min")]
    pub canary_confidence_min: f64,
    /// Target scheduler wakeup interval in minutes (defaults to 240 min = 4h UKP check cadence).
    #[serde(default = "default_scheduler_interval_minutes")]
    pub scheduler_interval_minutes: u32,
    /// Amber kept in local reagent bag; excess is deposited into the Shared Bank.
    #[serde(default = "default_amber_reserve_per_wizard")]
    pub shared_bank_amber_reserve: u32,
    /// Ensure every wizard swaps into Energy gear before switching/logging out.
    #[serde(default = "default_true")]
    pub enforce_pre_logout_energy_gear: bool,
    /// Hard-coded false safety invariant: never spend Crowns.
    pub allow_crown_purchases: bool,
}

impl Default for DailyCircuitPolicy {
    fn default() -> Self {
        Self {
            max_wizards_per_sweep: default_max_wizards_per_sweep(),
            wilt_elder_threshold: default_wilt_threshold(),
            canary_confidence_min: default_canary_confidence_min(),
            scheduler_interval_minutes: default_scheduler_interval_minutes(),
            shared_bank_amber_reserve: default_amber_reserve_per_wizard(),
            enforce_pre_logout_energy_gear: true,
            allow_crown_purchases: false,
        }
    }
}

/// Snapshot of a single wizard slot participating in the daily utility circuit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WizardDailyProfile {
    pub slot_index: usize,
    pub wizard_name: String,
    pub school: MagicSchool,
    pub level: u32,
    pub is_active_slot: bool,
    pub current_energy: u32,
    #[serde(default = "default_max_energy")]
    pub max_energy: u32,
    pub has_energy_gear_set: bool,
    pub is_energy_gear_equipped: bool,
    pub gardening_rank: u32,
    pub has_gardening_house: bool,
    pub garden_strategy: GardenHarvestStrategy,
    pub freeze_for_double_gardening: bool,
    pub min_full_garden_energy: u32,
    pub canary_progress_to_elder: Option<f64>,
    pub canary_confidence: Option<f64>,
    pub mature_count: u32,
    pub elder_count: u32,
    pub wilting_count: u32,
    pub has_pending_needs: bool,
    pub has_blacksmiths_fjord: bool,
    pub forge_ready: bool,
    pub crafting_slots_ready: u32,
    pub current_amber: u32,
    pub excess_mega_snacks: u32,
    pub current_gold: u32,
    pub max_gold: u32,
    pub active_ui_prompt_text: Option<String>,
}

impl Default for WizardDailyProfile {
    fn default() -> Self {
        Self {
            slot_index: 0,
            wizard_name: String::new(),
            school: MagicSchool::Fire,
            level: 1,
            is_active_slot: false,
            current_energy: 0,
            max_energy: default_max_energy(),
            has_energy_gear_set: false,
            is_energy_gear_equipped: false,
            gardening_rank: 1,
            has_gardening_house: false,
            garden_strategy: GardenHarvestStrategy::FullElderReSeed,
            freeze_for_double_gardening: false,
            min_full_garden_energy: 40,
            canary_progress_to_elder: None,
            canary_confidence: None,
            mature_count: 0,
            elder_count: 0,
            wilting_count: 0,
            has_pending_needs: false,
            has_blacksmiths_fjord: false,
            forge_ready: false,
            crafting_slots_ready: 0,
            current_amber: 0,
            excess_mega_snacks: 0,
            current_gold: 0,
            max_gold: 300_000,
            active_ui_prompt_text: None,
        }
    }
}

/// Request payload for `plan_daily_circuit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DailyCircuitRequest {
    pub wizards: Vec<WizardDailyProfile>,
    pub policy: DailyCircuitPolicy,
    pub active_ui_prompt_text: Option<String>,
}

/// Ordered action kinds emitted by `DailyCircuitOrchestrator`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DailyCircuitAction {
    AbortCrownPrompt {
        wizard_name: String,
        prompt_text: String,
        key: String,
    },
    SwitchWizardSlot {
        slot_index: usize,
        wizard_name: String,
    },
    DeferGardenVisit {
        wizard_name: String,
        reason: String,
    },
    PortHomeAndAlign {
        wizard_name: String,
    },
    InspectCanaryPlant {
        wizard_name: String,
    },
    AbortUnreliableCanary {
        wizard_name: String,
        confidence: String,
    },
    HarvestGardenAndReSeed {
        wizard_name: String,
        mature_count: u32,
        elder_count: u32,
    },
    HarvestMatureKeepNeeds {
        wizard_name: String,
        mature_count: u32,
        canary_progress_pct: u32,
    },
    TendGardenNeeds {
        wizard_name: String,
        wilt_reset: bool,
    },
    CollectBlacksmithsFjordForge {
        wizard_name: String,
    },
    CollectCraftingSlots {
        wizard_name: String,
        slots_ready: u32,
    },
    DepositToSharedBank {
        wizard_name: String,
        amber_amount: u32,
        mega_snacks_amount: u32,
    },
    EquipEnergyGearBeforeLogout {
        wizard_name: String,
    },
    SafeExitToCommons {
        wizard_name: String,
    },
    CircuitComplete {
        wizards_visited: usize,
        next_wakeup_minutes: u32,
    },
}

/// Concrete step inside a planned account sweep.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyCircuitStep {
    pub step_index: usize,
    pub wizard_name: String,
    pub slot_index: usize,
    pub action: DailyCircuitAction,
    pub rationale: String,
}

/// Planned multi-wizard daily sweep returned by `plan_daily_circuit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyCircuitPlan {
    pub crown_blocked: bool,
    pub ordered_wizard_slots: Vec<usize>,
    pub deferred_wizards: Vec<String>,
    pub total_amber_to_bank: u32,
    pub total_mega_snacks_to_bank: u32,
    pub total_forges_to_collect: u32,
    pub energy_gear_swaps_planned: u32,
    pub next_wakeup_minutes: u32,
    pub steps: Vec<DailyCircuitStep>,
}

fn contains_crown_prompt(prompt: Option<&str>) -> Option<String> {
    let raw = prompt?;
    let lower = raw.to_ascii_lowercase();
    if lower.contains("crown")
        || lower.contains("buy with crowns")
        || lower.contains("speed up")
        || lower.contains("energy elixir")
        || lower.contains("henchm")
    {
        Some(raw.to_string())
    } else {
        None
    }
}

fn push_step(
    steps: &mut Vec<DailyCircuitStep>,
    wizard: &WizardDailyProfile,
    action: DailyCircuitAction,
    rationale: String,
) {
    steps.push(DailyCircuitStep {
        step_index: steps.len(),
        wizard_name: wizard.wizard_name.clone(),
        slot_index: wizard.slot_index,
        action,
        rationale,
    });
}

fn wizard_needs_garden_visit(w: &WizardDailyProfile, policy: &DailyCircuitPolicy) -> bool {
    if !w.has_gardening_house {
        return false;
    }
    w.mature_count > 0
        || w.elder_count > 0
        || w.wilting_count > 0
        || w.has_pending_needs
        || w.garden_strategy == GardenHarvestStrategy::WiltReviveInfiniteMature
            && w.canary_progress_to_elder
                .is_some_and(|p| p >= policy.wilt_elder_threshold)
}

/// Stateless planner for `DailyCircuitOrchestrator` (`daily.plan-circuit`).
pub struct DailyCircuitOrchestrator;

impl DailyCircuitOrchestrator {
    /// Produces a deterministic, visit-clock-safe, energy-gear-preserving daily sweep across wizards.
    pub fn plan(req: &DailyCircuitRequest) -> DailyCircuitPlan {
        let mut steps = Vec::new();
        let mut ordered_wizard_slots = Vec::new();
        let mut deferred_wizards = Vec::new();
        let mut total_amber_to_bank = 0u32;
        let mut total_mega_snacks_to_bank = 0u32;
        let mut total_forges_to_collect = 0u32;
        let mut energy_gear_swaps_planned = 0u32;

        // Global UI guard: never interact when any Crown prompt is visible.
        if let Some(prompt) = contains_crown_prompt(req.active_ui_prompt_text.as_deref()) {
            let holder = req
                .wizards
                .first()
                .cloned()
                .unwrap_or_else(|| WizardDailyProfile {
                    wizard_name: "account".to_string(),
                    ..Default::default()
                });
            push_step(
                &mut steps,
                &holder,
                DailyCircuitAction::AbortCrownPrompt {
                    wizard_name: holder.wizard_name.clone(),
                    prompt_text: prompt,
                    key: "ESCAPE".to_string(),
                },
                "Crown Shop / speedup prompt detected globally; emit ESCAPE and halt sweep."
                    .to_string(),
            );
            return DailyCircuitPlan {
                crown_blocked: true,
                ordered_wizard_slots,
                deferred_wizards,
                total_amber_to_bank,
                total_mega_snacks_to_bank,
                total_forges_to_collect,
                energy_gear_swaps_planned,
                next_wakeup_minutes: req.policy.scheduler_interval_minutes,
                steps,
            };
        }

        // Order active wizard first to minimize redundant login/logout transitions, then ascending slot index.
        let mut sorted: Vec<&WizardDailyProfile> = req
            .wizards
            .iter()
            .take(req.policy.max_wizards_per_sweep)
            .collect();
        sorted.sort_by_key(|w| (!w.is_active_slot, w.slot_index));

        for wizard in sorted {
            if let Some(prompt) = contains_crown_prompt(wizard.active_ui_prompt_text.as_deref()) {
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::AbortCrownPrompt {
                        wizard_name: wizard.wizard_name.clone(),
                        prompt_text: prompt,
                        key: "ESCAPE".to_string(),
                    },
                    "Wizard UI shows forbidden Crown Shop prompt; emit ESCAPE and abort sweep."
                        .to_string(),
                );
                return DailyCircuitPlan {
                    crown_blocked: true,
                    ordered_wizard_slots,
                    deferred_wizards,
                    total_amber_to_bank,
                    total_mega_snacks_to_bank,
                    total_forges_to_collect,
                    energy_gear_swaps_planned,
                    next_wakeup_minutes: req.policy.scheduler_interval_minutes,
                    steps,
                };
            }

            let needs_garden = wizard_needs_garden_visit(wizard, &req.policy);
            let amber_excess = wizard
                .current_amber
                .saturating_sub(req.policy.shared_bank_amber_reserve);
            let needs_bank = amber_excess > 0 || wizard.excess_mega_snacks > 0;
            let needs_forge = wizard.has_blacksmiths_fjord && wizard.forge_ready;
            let needs_craft = wizard.crafting_slots_ready > 0;
            let needs_gear_swap = req.policy.enforce_pre_logout_energy_gear
                && wizard.has_energy_gear_set
                && !wizard.is_energy_gear_equipped;

            // Check visit-clock deferrals before ever switching / zoning into the house.
            let garden_deferred_reason: Option<&'static str> = if !needs_garden {
                None
            } else if wizard.freeze_for_double_gardening {
                Some("freeze_for_double_gardening is enabled; skip house load to keep crop clock paused.")
            } else if wizard.current_energy < wizard.min_full_garden_energy
                && (wizard.has_pending_needs || wizard.wilting_count > 0)
            {
                Some("current_energy below min_full_garden_energy; skip house load to prevent half-tended wilt desync.")
            } else {
                None
            };

            let has_non_garden_work = needs_bank || needs_forge || needs_craft || needs_gear_swap;
            if !needs_garden && !has_non_garden_work {
                continue;
            }
            if let Some(deferred_reason) = garden_deferred_reason {
                if !has_non_garden_work {
                    deferred_wizards.push(wizard.wizard_name.clone());
                    push_step(
                        &mut steps,
                        wizard,
                        DailyCircuitAction::DeferGardenVisit {
                            wizard_name: wizard.wizard_name.clone(),
                            reason: deferred_reason.to_string(),
                        },
                        "Skipping wizard load/visit so garden clock stays paused until energy or Double Gardening window is ready.".to_string(),
                    );
                    continue;
                }
            }

            ordered_wizard_slots.push(wizard.slot_index);
            if !wizard.is_active_slot {
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::SwitchWizardSlot {
                        slot_index: wizard.slot_index,
                        wizard_name: wizard.wizard_name.clone(),
                    },
                    format!(
                        "Switch character slot to {} (slot {}).",
                        wizard.wizard_name, wizard.slot_index
                    ),
                );
            }

            let mut loaded_house = false;
            if needs_garden {
                if let Some(defer_reason) = garden_deferred_reason {
                    deferred_wizards.push(wizard.wizard_name.clone());
                    push_step(
                        &mut steps,
                        wizard,
                        DailyCircuitAction::DeferGardenVisit {
                            wizard_name: wizard.wizard_name.clone(),
                            reason: defer_reason.to_string(),
                        },
                        "Garden house load deferred while handling Safe-Hub / Bank / Gear tasks."
                            .to_string(),
                    );
                } else {
                    loaded_house = true;
                    push_step(
                        &mut steps,
                        wizard,
                        DailyCircuitAction::PortHomeAndAlign {
                            wizard_name: wizard.wizard_name.clone(),
                        },
                        "Port HOME to fixed house teleporter pad facing center target.".to_string(),
                    );
                    push_step(
                        &mut steps,
                        wizard,
                        DailyCircuitAction::InspectCanaryPlant {
                            wizard_name: wizard.wizard_name.clone(),
                        },
                        "Inspect designated canary plant tooltip ROI before casting needs."
                            .to_string(),
                    );

                    let confidence = wizard.canary_confidence.unwrap_or(1.0);
                    if wizard.garden_strategy == GardenHarvestStrategy::WiltReviveInfiniteMature
                        && confidence < req.policy.canary_confidence_min
                    {
                        push_step(
                            &mut steps,
                            wizard,
                            DailyCircuitAction::AbortUnreliableCanary {
                                wizard_name: wizard.wizard_name.clone(),
                                confidence: format!("{confidence:.2}"),
                            },
                            format!(
                                "Canary confidence {confidence:.2} < {:.2} threshold; abort tending and exit cleanly.",
                                req.policy.canary_confidence_min
                            ),
                        );
                    } else {
                        match wizard.garden_strategy {
                            GardenHarvestStrategy::FullElderReSeed => {
                                if wizard.mature_count > 0 || wizard.elder_count > 0 {
                                    push_step(
                                        &mut steps,
                                        wizard,
                                        DailyCircuitAction::HarvestGardenAndReSeed {
                                            wizard_name: wizard.wizard_name.clone(),
                                            mature_count: wizard.mature_count,
                                            elder_count: wizard.elder_count,
                                        },
                                        "Harvest ready crops and re-seed empty FullElderReSeed beds."
                                            .to_string(),
                                    );
                                }
                                if wizard.has_pending_needs {
                                    push_step(
                                        &mut steps,
                                        wizard,
                                        DailyCircuitAction::TendGardenNeeds {
                                            wizard_name: wizard.wizard_name.clone(),
                                            wilt_reset: false,
                                        },
                                        "Cast Large Area need/pest spell onto center anchor."
                                            .to_string(),
                                    );
                                }
                            }
                            GardenHarvestStrategy::WiltReviveInfiniteMature => {
                                let progress = wizard.canary_progress_to_elder.unwrap_or(0.0);
                                let progress_pct = ((progress.clamp(0.0, 1.0)) * 100.0) as u32;
                                if wizard.wilting_count > 0 {
                                    if wizard.mature_count > 0 {
                                        push_step(
                                            &mut steps,
                                            wizard,
                                            DailyCircuitAction::HarvestMatureKeepNeeds {
                                                wizard_name: wizard.wizard_name.clone(),
                                                mature_count: wizard.mature_count,
                                                canary_progress_pct: progress_pct,
                                            },
                                            "Harvest remaining Mature before completing Wilt-Revive reset."
                                                .to_string(),
                                        );
                                    }
                                    push_step(
                                        &mut steps,
                                        wizard,
                                        DailyCircuitAction::TendGardenNeeds {
                                            wizard_name: wizard.wizard_name.clone(),
                                            wilt_reset: true,
                                        },
                                        "Plants are Wilting; cast Large Area needs ONLY (never Revive!) to reset UKP back to Young."
                                            .to_string(),
                                    );
                                } else if progress >= req.policy.wilt_elder_threshold {
                                    if wizard.mature_count > 0 || wizard.has_pending_needs {
                                        push_step(
                                            &mut steps,
                                            wizard,
                                            DailyCircuitAction::HarvestMatureKeepNeeds {
                                                wizard_name: wizard.wizard_name.clone(),
                                                mature_count: wizard.mature_count,
                                                canary_progress_pct: progress_pct,
                                            },
                                            format!(
                                                "Canary at {progress_pct}% (>= 80% Wilt-Revive window): harvest Mature ONLY and intentionally withhold needs so patch wilts before Elder."
                                            ),
                                        );
                                    }
                                } else {
                                    if wizard.mature_count > 0 {
                                        push_step(
                                            &mut steps,
                                            wizard,
                                            DailyCircuitAction::HarvestGardenAndReSeed {
                                                wizard_name: wizard.wizard_name.clone(),
                                                mature_count: wizard.mature_count,
                                                elder_count: 0,
                                            },
                                            "Harvest Mature drops safely below 80% Elder threshold."
                                                .to_string(),
                                        );
                                    }
                                    if wizard.has_pending_needs {
                                        push_step(
                                            &mut steps,
                                            wizard,
                                            DailyCircuitAction::TendGardenNeeds {
                                                wizard_name: wizard.wizard_name.clone(),
                                                wilt_reset: false,
                                            },
                                            "Tend Large Area needs while safely below Wilt-Revive cutoff."
                                                .to_string(),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if needs_forge {
                loaded_house = true;
                total_forges_to_collect += 1;
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::CollectBlacksmithsFjordForge {
                        wizard_name: wizard.wizard_name.clone(),
                    },
                    "Harvest ready daily Blacksmith's Fjord Forge reagent drop.".to_string(),
                );
            }

            if needs_craft {
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::CollectCraftingSlots {
                        wizard_name: wizard.wizard_name.clone(),
                        slots_ready: wizard.crafting_slots_ready,
                    },
                    format!(
                        "Collect/refresh {} ready housing crafting station slot(s).",
                        wizard.crafting_slots_ready
                    ),
                );
            }

            if needs_bank {
                total_amber_to_bank += amber_excess;
                total_mega_snacks_to_bank += wizard.excess_mega_snacks;
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::DepositToSharedBank {
                        wizard_name: wizard.wizard_name.clone(),
                        amber_amount: amber_excess,
                        mega_snacks_amount: wizard.excess_mega_snacks,
                    },
                    format!(
                        "Consolidate {amber_excess} excess Amber and {} Mega Snack(s) into Shared Bank.",
                        wizard.excess_mega_snacks
                    ),
                );
            }

            if needs_gear_swap {
                energy_gear_swaps_planned += 1;
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::EquipEnergyGearBeforeLogout {
                        wizard_name: wizard.wizard_name.clone(),
                    },
                    "Equip Energy gear set before logging out / switching so offline regen runs at max cap."
                        .to_string(),
                );
            }

            if loaded_house {
                push_step(
                    &mut steps,
                    wizard,
                    DailyCircuitAction::SafeExitToCommons {
                        wizard_name: wizard.wizard_name.clone(),
                    },
                    "Immediately port back to Commons/Dorm so house unloads and garden clock freezes cleanly."
                        .to_string(),
                );
            }
        }

        let summary_wizard = req
            .wizards
            .first()
            .cloned()
            .unwrap_or_else(|| WizardDailyProfile {
                wizard_name: "account".to_string(),
                ..Default::default()
            });
        push_step(
            &mut steps,
            &summary_wizard,
            DailyCircuitAction::CircuitComplete {
                wizards_visited: ordered_wizard_slots.len(),
                next_wakeup_minutes: req.policy.scheduler_interval_minutes,
            },
            format!(
                "Sweep complete across {} wizard slot(s); reschedule next check in {} min.",
                ordered_wizard_slots.len(),
                req.policy.scheduler_interval_minutes
            ),
        );

        DailyCircuitPlan {
            crown_blocked: false,
            ordered_wizard_slots,
            deferred_wizards,
            total_amber_to_bank,
            total_mega_snacks_to_bank,
            total_forges_to_collect,
            energy_gear_swaps_planned,
            next_wakeup_minutes: req.policy.scheduler_interval_minutes,
            steps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilt_revive_withholds_needs_above_eighty_percent_and_resets_when_wilting() {
        let req = DailyCircuitRequest {
            wizards: alloc::vec![
                WizardDailyProfile {
                    slot_index: 0,
                    wizard_name: "Caleb FireBlade".to_string(),
                    is_active_slot: true,
                    current_energy: 145,
                    max_energy: 145,
                    has_energy_gear_set: true,
                    is_energy_gear_equipped: false,
                    has_gardening_house: true,
                    garden_strategy: GardenHarvestStrategy::WiltReviveInfiniteMature,
                    min_full_garden_energy: 40,
                    canary_progress_to_elder: Some(0.84),
                    canary_confidence: Some(0.97),
                    mature_count: 68,
                    has_pending_needs: true,
                    current_amber: 19,
                    ..Default::default()
                },
                WizardDailyProfile {
                    slot_index: 1,
                    wizard_name: "Ashley Myth".to_string(),
                    is_active_slot: false,
                    current_energy: 95,
                    max_energy: 110,
                    has_energy_gear_set: true,
                    is_energy_gear_equipped: true,
                    has_gardening_house: true,
                    garden_strategy: GardenHarvestStrategy::WiltReviveInfiniteMature,
                    min_full_garden_energy: 40,
                    canary_progress_to_elder: Some(0.86),
                    canary_confidence: Some(0.95),
                    wilting_count: 68,
                    has_pending_needs: true,
                    has_blacksmiths_fjord: true,
                    forge_ready: true,
                    ..Default::default()
                },
            ],
            policy: DailyCircuitPolicy::default(),
            active_ui_prompt_text: None,
        };

        let plan = DailyCircuitOrchestrator::plan(&req);
        assert!(!plan.crown_blocked);
        assert_eq!(plan.ordered_wizard_slots, alloc::vec![0, 1]);
        assert_eq!(plan.total_amber_to_bank, 14); // 19 - 5 reserve
        assert_eq!(plan.total_forges_to_collect, 1);
        assert_eq!(plan.energy_gear_swaps_planned, 1);

        // Wizard 0 should harvest Mature ONLY and NOT tend needs, then equip Energy gear + exit to Commons
        assert!(plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::HarvestMatureKeepNeeds { wizard_name, mature_count: 68, canary_progress_pct: 84 } if wizard_name == "Caleb FireBlade"
        )));
        assert!(!plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::TendGardenNeeds { wizard_name, .. } if wizard_name == "Caleb FireBlade"
        )));
        assert!(plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::EquipEnergyGearBeforeLogout { wizard_name } if wizard_name == "Caleb FireBlade"
        )));

        // Wizard 1 is wilting: must switch slot, tend Wilt-Revive needs (wilt_reset: true), and collect forge
        assert!(plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::SwitchWizardSlot { slot_index: 1, .. }
        )));
        assert!(plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::TendGardenNeeds { wizard_name, wilt_reset: true } if wizard_name == "Ashley Myth"
        )));
        assert!(plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::CollectBlacksmithsFjordForge { wizard_name } if wizard_name == "Ashley Myth"
        )));
    }

    #[test]
    fn defers_low_energy_or_double_gardening_and_aborts_unreliable_canary_and_crowns() {
        let req = DailyCircuitRequest {
            wizards: alloc::vec![
                WizardDailyProfile {
                    slot_index: 0,
                    wizard_name: "LowEnergyWizard".to_string(),
                    is_active_slot: true,
                    current_energy: 22,
                    min_full_garden_energy: 40,
                    has_gardening_house: true,
                    has_pending_needs: true,
                    ..Default::default()
                },
                WizardDailyProfile {
                    slot_index: 1,
                    wizard_name: "DoubleGardenHold".to_string(),
                    has_gardening_house: true,
                    freeze_for_double_gardening: true,
                    elder_count: 69,
                    ..Default::default()
                },
                WizardDailyProfile {
                    slot_index: 2,
                    wizard_name: "BlurryCanaryWizard".to_string(),
                    current_energy: 120,
                    has_gardening_house: true,
                    garden_strategy: GardenHarvestStrategy::WiltReviveInfiniteMature,
                    canary_progress_to_elder: Some(0.50),
                    canary_confidence: Some(0.61),
                    has_pending_needs: true,
                    ..Default::default()
                },
            ],
            policy: DailyCircuitPolicy::default(),
            active_ui_prompt_text: None,
        };

        let plan = DailyCircuitOrchestrator::plan(&req);
        assert_eq!(plan.deferred_wizards.len(), 2);
        assert_eq!(plan.ordered_wizard_slots, alloc::vec![2]);
        assert!(plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::AbortUnreliableCanary { wizard_name, .. } if wizard_name == "BlurryCanaryWizard"
        )));
        assert!(!plan.steps.iter().any(|s| matches!(
            &s.action,
            DailyCircuitAction::TendGardenNeeds { wizard_name, .. } if wizard_name == "BlurryCanaryWizard"
        )));

        let crown_req = DailyCircuitRequest {
            active_ui_prompt_text: Some("Buy Major Energy Elixir for 250 Crowns?".to_string()),
            ..req
        };
        let crown_plan = DailyCircuitOrchestrator::plan(&crown_req);
        assert!(crown_plan.crown_blocked);
        assert!(matches!(
            &crown_plan.steps[0].action,
            DailyCircuitAction::AbortCrownPrompt { key, .. } if key == "ESCAPE"
        ));
    }
}
