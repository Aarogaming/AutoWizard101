//! `quest_combat_autopilot`: Closed-loop end-to-end Questing, Auto-Battle, Dungeon,
//! Overworld Pickup, and Safe-Hub Downtime arbiter (`autopilot.evaluate-tick`).
//!
//! Coordinates existing `maelstrom-w101` subsystems behind one stateless JSON tick:
//! 1. Unconditional Crown Shop / Elixir / Speedup prompt blocking (`ESCAPE`).
//! 2. Loading screen & cleanup holds (`WaitForTransition`).
//! 3. Live combat delegation + Pet Will-Cast / TC Sideboard readiness (`ExecuteCombatBattleTurn`).
//! 4. Active NPC/Story dialogue advancement (`AdvanceQuestDialogue`).
//! 5. Interior Dungeon floor/wisp/puzzle/boss progression via `DungeonInstanceConductor`.
//! 6. Out-of-combat vitals recovery (Potions or Commons Mark+Recall refill).
//! 7. Pre-pull `CombatKnowledgePack` / quest-archetype `DeckProfileTag` checks.
//! 8. Mob-hazard-safe Overworld Reagents / Wooden Chests (`reagent_and_loot_collector`) &
//!    Cantrip Chests (`pet_and_cantrip_arbiter`).
//! 9. Quest tracker parsing (`W101QuestFact::parse_from_text`) -> Navigation / Sigil / Pull.
//! 10. Safe-Hub Energy-cap fallback into Side-Activity / Daily Circuit.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.autopilot.evaluate-tick",
        inputs: &["state-snapshot", "policy"],
        outputs: &["tick-action"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Resources,
            maelstrom_core::data_service::DataTopic::Intent,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

use maelstrom_core::goap::DeckProfileTag;

use crate::combat_knowledge_pack::CombatKnowledgePack;
use crate::combat_turn_evaluator::MagicSchool;
use crate::dungeon_instance_conductor::{
    DungeonInstanceAction, DungeonInstanceConductor, DungeonInstanceContext,
};
use crate::pet_and_cantrip_arbiter::{CantripChestType, CantripEnergyPool};
use crate::progression_supervisor::{ProgressionAction, ProgressionContext, ProgressionSupervisor};
use crate::quest_interpreter::{QuestArchetype, W101QuestFact};
use crate::reagent_and_loot_collector::{
    classify_reagent, parse_interact_prompt, ReagentRarity, WorldInteractKind,
};
use crate::world_topology_pack::WorldTopologyPack;

/// One `autopilot_policy` value from the W101 pack (`games/w101/combat_policy.json`), or
/// `closed` if the embedded file ever fails to parse. Each `closed` value disables the gate it
/// feeds rather than acting on a guessed number.
pub(crate) fn pack_autopilot(key: &str, closed: f64) -> f64 {
    maelstrom_core::policy_tables::PackPolicy::parse(
        crate::combat_turn_evaluator::PACK_COMBAT_POLICY,
        "/autopilot_policy",
    )
    .and_then(|p| p.number(key))
    .unwrap_or(closed)
}

/// Closed: rest unless health is full.
fn default_health_threshold() -> f64 {
    pack_autopilot("low_health_ratio", 1.0)
}

/// Closed: rest unless mana is full.
fn default_mana_threshold() -> f64 {
    pack_autopilot("low_mana_ratio", 1.0)
}

/// Closed: no hostile is ever far enough for a reagent detour.
fn default_mob_safety_buffer() -> f64 {
    pack_autopilot("reagent_mob_safety_buffer", f64::MAX)
}

/// Closed: no cantrip chest is ever close enough.
fn default_cantrip_radius() -> f64 {
    pack_autopilot("cantrip_chest_max_distance", 0.0)
}

/// Closed: an energy ratio never reaches 2, so no side activity starts.
fn default_energy_trigger() -> f64 {
    pack_autopilot("side_activity_energy_ratio", 2.0)
}

fn default_max_energy() -> u32 {
    100
}

fn default_deck_tag() -> DeckProfileTag {
    DeckProfileTag::MobAoE
}

/// Policy thresholds governing one end-to-end autopilot tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutopilotPolicy {
    #[serde(default = "default_health_threshold")]
    pub low_health_ratio: f64,
    #[serde(default = "default_mana_threshold")]
    pub low_mana_ratio: f64,
    #[serde(default = "default_mob_safety_buffer")]
    pub reagent_mob_safety_buffer: f64,
    #[serde(default = "default_cantrip_radius")]
    pub cantrip_chest_max_distance: f64,
    #[serde(default = "default_energy_trigger")]
    pub side_activity_energy_ratio: f64,
    pub enable_reagent_detours: bool,
    pub enable_cantrip_chests: bool,
    pub enable_side_activity_fallback: bool,
}

impl Default for AutopilotPolicy {
    fn default() -> Self {
        Self {
            low_health_ratio: default_health_threshold(),
            low_mana_ratio: default_mana_threshold(),
            reagent_mob_safety_buffer: default_mob_safety_buffer(),
            cantrip_chest_max_distance: default_cantrip_radius(),
            side_activity_energy_ratio: default_energy_trigger(),
            enable_reagent_detours: true,
            enable_cantrip_chests: true,
            enable_side_activity_fallback: true,
        }
    }
}

/// Optional nearby Overworld collectible snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NearbyWorldCollectible {
    pub name: String,
    pub distance: f64,
    pub nearest_hostile_distance: f64,
}

/// Optional nearby Overworld Cantrip Chest snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NearbyCantripChest {
    pub chest_type: CantripChestType,
    pub distance: f64,
    pub allies_present: usize,
}

/// Unified perception snapshot consumed by `AutopilotOrchestrator::evaluate_tick`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutopilotStateSnapshot {
    pub active_ui_prompt_text: Option<String>,
    pub loading: bool,
    pub in_combat: bool,
    pub dialogue_open: bool,
    pub in_dungeon_instance: bool,
    /// A request that leaves this out is not safe.
    #[serde(default)]
    pub is_safe_from_mobs: bool,

    // Character & vitals (tri-state Option: None = unread/unknown, NEVER defaulted to full 1.0)
    pub wizard_level: u32,
    pub wizard_school: MagicSchool,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub potions_available: u32,
    pub current_energy: u32,
    #[serde(default = "default_max_energy")]
    pub max_energy: u32,
    pub cantrip_energy: u32,
    pub backpack_used: u32,
    pub backpack_max: u32,
    pub current_gold: u32,
    pub max_gold: u32,
    #[serde(default = "default_deck_tag")]
    pub active_deck_tag: DeckProfileTag,
    pub gear_damage_bonus: f64,
    pub has_feint_trained: bool,
    pub has_sky_iron_hasta: bool,
    pub highest_sun_enchant_bonus: u32,

    // Location & navigation
    pub current_zone: String,
    pub current_x: f64,
    pub current_y: f64,
    pub current_z: f64,
    pub consecutive_nav_stalls: u32,
    pub interact_prompt_text: Option<String>,

    // Active quest state (raw tracker line or structured fact)
    pub quest_title: Option<String>,
    pub quest_tracker_line: Option<String>,
    pub is_mainline_quest: bool,
    pub quest_compass_deg: Option<f64>,
    pub active_quest: Option<W101QuestFact>,
    pub target_enemy_school: Option<MagicSchool>,
    pub active_boss_name: Option<String>,

    // Dungeon interior fields
    pub dungeon_name: Option<String>,
    pub current_dungeon_floor: u32,
    pub total_dungeon_floors: u32,
    pub current_dungeon_floor_cleared: bool,
    pub wisp_visible: bool,
    pub puzzle_prompt_visible: bool,

    // World opportunities & combat aux hints
    pub silver_chest_active: bool,
    pub fishing_pond_active: bool,
    pub fairgrounds_game_active: Option<String>,
    pub nearby_collectible: Option<NearbyWorldCollectible>,
    pub nearby_cantrip_chest: Option<NearbyCantripChest>,
    pub pet_will_cast_ready: bool,
    pub tc_draw_recommended: bool,
}

impl Default for AutopilotStateSnapshot {
    fn default() -> Self {
        Self {
            active_ui_prompt_text: None,
            loading: false,
            in_combat: false,
            dialogue_open: false,
            in_dungeon_instance: false,
            is_safe_from_mobs: true,
            wizard_level: 1,
            wizard_school: MagicSchool::Fire,
            health_ratio: None,
            mana_ratio: None,
            potions_available: 0,
            current_energy: 0,
            max_energy: default_max_energy(),
            cantrip_energy: 0,
            backpack_used: 0,
            backpack_max: 80,
            current_gold: 0,
            max_gold: 100_000,
            active_deck_tag: DeckProfileTag::MobAoE,
            gear_damage_bonus: 0.0,
            has_feint_trained: false,
            has_sky_iron_hasta: false,
            highest_sun_enchant_bonus: 0,
            current_zone: "COMMONS".to_string(),
            current_x: 0.0,
            current_y: 0.0,
            current_z: 0.0,
            consecutive_nav_stalls: 0,
            interact_prompt_text: None,
            quest_title: None,
            quest_tracker_line: None,
            is_mainline_quest: true,
            quest_compass_deg: None,
            active_quest: None,
            target_enemy_school: None,
            active_boss_name: None,
            dungeon_name: None,
            current_dungeon_floor: 0,
            total_dungeon_floors: 1,
            current_dungeon_floor_cleared: false,
            wisp_visible: false,
            puzzle_prompt_visible: false,
            silver_chest_active: false,
            fishing_pond_active: false,
            fairgrounds_game_active: None,
            nearby_collectible: None,
            nearby_cantrip_chest: None,
            pet_will_cast_ready: false,
            tc_draw_recommended: false,
        }
    }
}

/// Request wrapper for `AutopilotOrchestrator::evaluate_tick`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AutopilotTickRequest {
    pub snapshot: AutopilotStateSnapshot,
    pub policy: AutopilotPolicy,
}

/// Closed-loop tick action emitted by `AutopilotOrchestrator`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutopilotTickAction {
    AbortCrownPrompt {
        prompt_text: String,
        key: String,
    },
    WaitForTransition {
        reason: String,
    },
    ExecuteCombatBattleTurn {
        prefer_pet_will_cast: bool,
        prefer_tc_sideboard: bool,
    },
    AdvanceQuestDialogue {
        key: String,
    },
    ExecuteDungeonAction {
        action_label: String,
        target_deck_tag: Option<DeckProfileTag>,
    },
    ConsumePotion {
        key: String,
    },
    DivertToCommonsRefill {
        reason: String,
    },
    DivertToInventoryCleanup {
        reason: String,
    },
    DivertToGoldSink {
        reason: String,
    },
    SwapDeckProfile {
        target_tag: DeckProfileTag,
        reason: String,
    },
    TakeMilestoneDetour {
        milestone: String,
    },
    HarvestSafeReagentOrChest {
        item_name: String,
        rarity: ReagentRarity,
        priority: u32,
        key: String,
    },
    OpenCantripChest {
        chest_type: CantripChestType,
        energy_cost: u32,
        key: String,
    },
    SolveSilverChestPuzzle,
    RunFishingSession {
        current_energy: u32,
    },
    PlayFairgroundsMiniGame {
        game_id: String,
    },
    EnterDungeonSigil {
        target_name: String,
        key: String,
    },
    MoveOrNavigateToQuest {
        goal_zone: String,
        target_name: String,
        archetype: String,
        interact_ready: bool,
    },
    EngageQuestMob {
        target_mob: String,
        goal_zone: String,
    },
    TriggerSideActivityOrDailyCircuit {
        reason: String,
    },
    IdleReady {
        reason: String,
    },
}

/// Decision envelope returned by `AutopilotOrchestrator::evaluate_tick`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutopilotDecision {
    pub crown_blocked: bool,
    /// True when combat or encounter engagement was held because health or mana was unread
    /// (owner 2026-12-03 rule: unread vitals may roam, never engage).
    #[serde(default)]
    pub engagement_held: bool,
    pub resolved_quest: Option<W101QuestFact>,
    pub action: AutopilotTickAction,
    pub rationale: String,
}

/// Returns `Some((health, mana))` only when BOTH gauges carry finite readings in `0.0..=1.0`.
/// Any missing, `NaN`, or out-of-range vital returns `None` so engagement fails closed.
fn readable_vitals(s: &AutopilotStateSnapshot) -> Option<(f64, f64)> {
    let hp = s
        .health_ratio
        .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))?;
    let mp = s
        .mana_ratio
        .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))?;
    Some((hp, mp))
}

/// Returns `true` only when `prompt` explicitly identifies a safe non-combat interaction
/// (NPC talk, reagent harvest, or wooden chest) permitted while vitals are unread.
fn is_safe_unread_interact_prompt(prompt: &str) -> bool {
    matches!(
        parse_interact_prompt(prompt),
        WorldInteractKind::NpcTalk { .. }
            | WorldInteractKind::ReagentHarvest { .. }
            | WorldInteractKind::WoodenChestLoot
    )
}

fn is_crown_prompt(text: Option<&str>) -> Option<String> {
    let raw = text?;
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

fn cantrip_chest_energy_cost(chest: &CantripChestType) -> u32 {
    match chest {
        CantripChestType::Solo => 10,
        CantripChestType::ThreeLock { .. } => 15,
    }
}

/// Stateless orchestrator driving one Tutorial-to-Endgame Quest + Auto-Battle + Dungeon tick.
pub struct AutopilotOrchestrator;

impl AutopilotOrchestrator {
    pub fn evaluate_tick(
        req: &AutopilotTickRequest,
        knowledge: &CombatKnowledgePack,
        topology: &WorldTopologyPack,
    ) -> AutopilotDecision {
        let s = &req.snapshot;
        let p = &req.policy;

        let vitals = readable_vitals(s);

        // 1. Hard Crown Shop exclusion guard
        if let Some(prompt) = is_crown_prompt(s.active_ui_prompt_text.as_deref()) {
            return AutopilotDecision {
                crown_blocked: true,
                engagement_held: false,
                resolved_quest: s.active_quest.clone(),
                action: AutopilotTickAction::AbortCrownPrompt {
                    prompt_text: prompt,
                    key: "ESCAPE".to_string(),
                },
                rationale: "Crown Shop / speedup prompt detected; emit ESCAPE and abort."
                    .to_string(),
            };
        }

        // 2. Loading transition hold
        if s.loading {
            return AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest: s.active_quest.clone(),
                action: AutopilotTickAction::WaitForTransition {
                    reason: "client-loading".to_string(),
                },
                rationale: "Client is loading; hold input until zone transition stabilizes."
                    .to_string(),
            };
        }

        // Resolve active quest fact either from explicit struct or raw HUD tracker line
        let resolved_quest = s.active_quest.clone().or_else(|| {
            s.quest_tracker_line.as_deref().and_then(|line| {
                W101QuestFact::parse_from_text(
                    s.quest_title.as_deref().unwrap_or("Active Quest"),
                    line,
                    s.is_mainline_quest,
                    s.quest_compass_deg,
                )
            })
        });

        // 3. Active Combat Battle: owner 2026-12-03 rule requires BOTH health and mana to be read
        //    before executing a combat turn; unread vitals hold fail-closed instead of defaulting full.
        if s.in_combat {
            if vitals.is_none() {
                return AutopilotDecision {
                    crown_blocked: false,
                    engagement_held: true,
                    resolved_quest,
                    action: AutopilotTickAction::WaitForTransition {
                        reason: "vitals-unreadable-combat-hold".to_string(),
                    },
                    rationale:
                        "Health or mana gauge is unread; holding combat turn execution (owner unread-vitals rule)."
                            .to_string(),
                };
            }
            return AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::ExecuteCombatBattleTurn {
                    prefer_pet_will_cast: s.pet_will_cast_ready,
                    prefer_tc_sideboard: s.tc_draw_recommended,
                },
                rationale:
                    "Active duel detected; execute verified turn plan (+ aux Will-Cast/TC check)."
                        .to_string(),
            };
        }

        // 4. Dialogue progression (Space)
        if s.dialogue_open {
            return AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::AdvanceQuestDialogue {
                    key: "SPACE".to_string(),
                },
                rationale: "NPC/story dialogue open; advance conversation via bounded SPACE pulse."
                    .to_string(),
            };
        }

        // 5. Out-of-combat Dungeon Interior Progression (before general quest nav)
        if s.in_dungeon_instance {
            let boss_name = s.active_boss_name.clone().or_else(|| {
                resolved_quest.as_ref().and_then(|q| {
                    (q.archetype == QuestArchetype::BossSigilInstance)
                        .then(|| q.target_entity_or_landmark.clone())
                })
            });
            let is_boss_room = s.current_dungeon_floor + 1 >= s.total_dungeon_floors.max(1)
                || boss_name.as_deref().is_some_and(|name| {
                    knowledge
                        .boss_profiles
                        .iter()
                        .any(|bp| bp.boss_name.eq_ignore_ascii_case(name))
                });
            let dctx = DungeonInstanceContext {
                dungeon_name: s
                    .dungeon_name
                    .clone()
                    .unwrap_or_else(|| s.current_zone.clone()),
                current_floor_index: s.current_dungeon_floor,
                total_expected_floors: s.total_dungeon_floors.max(1),
                is_boss_room,
                boss_name,
                boss_school: s.target_enemy_school,
                wizard_school: s.wizard_school,
                active_deck_tag: s.active_deck_tag,
                health_ratio: s.health_ratio,
                mana_ratio: s.mana_ratio,
                potions_available: s.potions_available,
                room_cleared: s.current_dungeon_floor_cleared,
                red_wisp_nearby: s
                    .wisp_visible
                    .then_some((s.current_x, s.current_y, s.current_z)),
                room_puzzle_prompt: s
                    .puzzle_prompt_visible
                    .then(|| "Interact Puzzle".to_string()),
                ..Default::default()
            };
            let decision = DungeonInstanceConductor::evaluate(&dctx);
            match decision.action {
                DungeonInstanceAction::DrinkPotionBeforeRoom => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ConsumePotion {
                            key: "CTRL+P".to_string(),
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::AwaitVitalsEvidence => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: true,
                        resolved_quest,
                        action: AutopilotTickAction::WaitForTransition {
                            reason: "vitals-unreadable-engagement-hold".to_string(),
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::SwapDungeonDeck { to, .. } => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::SwapDeckProfile {
                            target_tag: to,
                            reason: decision.rationale,
                        },
                        rationale: "Preparing counter deck before dungeon boss pull.".to_string(),
                    };
                }
                DungeonInstanceAction::CollectDungeonWisp { .. } => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ExecuteDungeonAction {
                            action_label: "CollectDungeonWisp".to_string(),
                            target_deck_tag: None,
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::SolveRoomPuzzle { .. } => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ExecuteDungeonAction {
                            action_label: "SolveRoomPuzzle".to_string(),
                            target_deck_tag: None,
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::EngageFloorEncounter { is_boss_room, .. } => {
                    if vitals.is_none() {
                        return AutopilotDecision {
                            crown_blocked: false,
                            engagement_held: true,
                            resolved_quest,
                            action: AutopilotTickAction::WaitForTransition {
                                reason: "vitals-unreadable-engagement-hold".to_string(),
                            },
                            rationale:
                                "Health or mana gauge is unread; holding dungeon encounter pull."
                                    .to_string(),
                        };
                    }
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ExecuteDungeonAction {
                            action_label: "EngageFloorEncounter".to_string(),
                            target_deck_tag: is_boss_room.then_some(DeckProfileTag::BossFeint),
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::ExitCompletedDungeon
                | DungeonInstanceAction::EmergencyExitDungeon { .. } => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ExecuteDungeonAction {
                            action_label: "ExitCompletedDungeon".to_string(),
                            target_deck_tag: None,
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::AdvanceToNextFloor { .. } => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ExecuteDungeonAction {
                            action_label: "AdvanceToNextFloor".to_string(),
                            target_deck_tag: None,
                        },
                        rationale: decision.rationale,
                    };
                }
                DungeonInstanceAction::ExecuteCombatRoom
                | DungeonInstanceAction::AdvanceDungeonDialogue => {}
            }
        }

        // 6. Active Silver Chest / Fairgrounds / Fishing sessions (explicitly opened or safe hub ponds)
        if s.silver_chest_active {
            return AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::SolveSilverChestPuzzle,
                rationale: "Active Silver Chest puzzle open; solve via SilverChestOrchestrator."
                    .to_string(),
            };
        }

        if let Some(fg_game) = s
            .fairgrounds_game_active
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty())
        {
            return AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::PlayFairgroundsMiniGame {
                    game_id: fg_game.to_string(),
                },
                rationale: format!(
                    "Fairgrounds mini-game '{fg_game}' open; solve via minigame.evaluate."
                ),
            };
        }

        if s.fishing_pond_active && s.is_safe_from_mobs && s.current_energy >= 3 {
            return AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::RunFishingSession {
                    current_energy: s.current_energy,
                },
                rationale: "Safe fishing pond active with energy >= 3; run acoustic/kinematic fishing session.".to_string(),
            };
        }

        // 7. Out-of-combat Vitals Recovery check (Potions -> Commons Refill) — only on read gauges.
        if let Some((hp, mp)) = vitals {
            if hp < p.low_health_ratio || mp < p.low_mana_ratio {
                if s.potions_available > 0 {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::ConsumePotion {
                            key: "CTRL+P".to_string(),
                        },
                        rationale:
                            "Health/mana below recovery threshold; drink potion before pulling."
                                .to_string(),
                    };
                }
                return AutopilotDecision {
                    crown_blocked: false,
                    engagement_held: false,
                    resolved_quest,
                    action: AutopilotTickAction::DivertToCommonsRefill {
                        reason:
                            "Potions empty and vitals low; PlaceMark and recall Commons for wisps."
                                .to_string(),
                    },
                    rationale: "Out of potions with low HP/Mana; divert to Commons recovery loop."
                        .to_string(),
                };
            }
        }

        // 7b. Live HUD Interact Prompt Classification (Crown block, Silver Chest open, Reagent harvest)
        if let Some(prompt) = s
            .interact_prompt_text
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            match parse_interact_prompt(prompt) {
                WorldInteractKind::CrownShopPurchase { item_name, .. } => {
                    return AutopilotDecision {
                        crown_blocked: true,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::AbortCrownPrompt {
                            prompt_text: item_name,
                            key: "ESCAPE".to_string(),
                        },
                        rationale:
                            "HUD interact prompt is a Crown Shop purchase; abort via ESCAPE."
                                .to_string(),
                    };
                }
                WorldInteractKind::SilverChestPuzzle if p.enable_reagent_detours => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::HarvestSafeReagentOrChest {
                            item_name: "Silver Chest".to_string(),
                            rarity: ReagentRarity::Exotic,
                            priority: 100,
                            key: "X".to_string(),
                        },
                        rationale:
                            "HUD shows nearby Silver Chest interact prompt; press X to open puzzle."
                                .to_string(),
                    };
                }
                WorldInteractKind::ReagentHarvest {
                    name,
                    rarity,
                    priority,
                } if p.enable_reagent_detours && s.is_safe_from_mobs => {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::HarvestSafeReagentOrChest {
                            item_name: name.clone(),
                            rarity,
                            priority,
                            key: "X".to_string(),
                        },
                        rationale: format!(
                            "HUD reagent prompt '{name}' ({rarity:?}, priority {priority}); press X to collect."
                        ),
                    };
                }
                WorldInteractKind::WoodenChestLoot
                    if p.enable_reagent_detours && s.is_safe_from_mobs =>
                {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::HarvestSafeReagentOrChest {
                            item_name: "Wooden Chest".to_string(),
                            rarity: ReagentRarity::WoodenChest,
                            priority: ReagentRarity::WoodenChest.base_priority(),
                            key: "X".to_string(),
                        },
                        rationale: "HUD Wooden Chest prompt detected while safe; press X to loot."
                            .to_string(),
                    };
                }
                _ => {}
            }
        }

        // 7. Opportunistic Overworld Reagent / WoodenChest pickup when mob buffer is clean
        if p.enable_reagent_detours && s.is_safe_from_mobs {
            if let Some(col) = &s.nearby_collectible {
                if col.nearest_hostile_distance >= p.reagent_mob_safety_buffer
                    && col.distance <= 80.0
                {
                    let (rarity, priority) = classify_reagent(&col.name);
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::HarvestSafeReagentOrChest {
                            item_name: col.name.clone(),
                            rarity,
                            priority,
                            key: "X".to_string(),
                        },
                        rationale: format!(
                            "Safe world pickup '{}' ({:?}, priority {}) outside mob hazard buffer.",
                            col.name, rarity, priority
                        ),
                    };
                }
            }
        }

        // 8. Opportunistic Field Cantrip Chest (proximity + energy + ally requirement check)
        if p.enable_cantrip_chests && s.is_safe_from_mobs {
            if let Some(chest) = &s.nearby_cantrip_chest {
                let cost = cantrip_chest_energy_cost(&chest.chest_type);
                let pool = CantripEnergyPool::new(s.cantrip_energy);
                if chest.distance <= p.cantrip_chest_max_distance
                    && chest.chest_type.can_attempt(chest.allies_present)
                    && pool.can_cast(cost)
                {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::OpenCantripChest {
                            chest_type: chest.chest_type,
                            energy_cost: cost,
                            key: "X".to_string(),
                        },
                        rationale: format!(
                            "Opening {:?} cantrip chest (cost {} cantrip energy, allies={}).",
                            chest.chest_type, cost, chest.allies_present
                        ),
                    };
                }
            }
        }

        // 9. Pre-pull Boss counter check against CombatKnowledgePack
        if let Some(boss) = s.active_boss_name.as_deref() {
            if knowledge
                .boss_profiles
                .iter()
                .any(|bp| bp.boss_name.eq_ignore_ascii_case(boss))
                && s.active_deck_tag != DeckProfileTag::BossFeint
                && s.is_safe_from_mobs
            {
                return AutopilotDecision {
                    crown_blocked: false,
                    engagement_held: false,
                    resolved_quest,
                    action: AutopilotTickAction::SwapDeckProfile {
                        target_tag: DeckProfileTag::BossFeint,
                        reason: format!(
                            "Boss '{boss}' matched in CombatKnowledgePack; equip BossFeint deck."
                        ),
                    },
                    rationale: format!("Pre-pull BossFeint deck swap for '{boss}'."),
                };
            }
        }

        let _ = topology.zones.len();

        // 10. ProgressionSupervisor arbitration (Inventory/Gold overflow, Deck swap, Milestones, Quest Nav/Pull)
        let sup_ctx = ProgressionContext {
            level: s.wizard_level,
            school: s.wizard_school,
            dialogue_open: s.dialogue_open,
            in_combat: s.in_combat,
            in_dungeon_instance: s.in_dungeon_instance,
            is_safe_from_mobs: s.is_safe_from_mobs,
            health_ratio: s.health_ratio,
            mana_ratio: s.mana_ratio,
            potions_available: s.potions_available,
            backpack_used: s.backpack_used,
            backpack_max: s.backpack_max.max(1),
            current_gold: s.current_gold,
            max_gold: s.max_gold.max(1),
            active_deck_tag: s.active_deck_tag,
            gear_damage_bonus: s.gear_damage_bonus,
            has_feint_trained: s.has_feint_trained,
            has_sky_iron_hasta: s.has_sky_iron_hasta,
            highest_sun_enchant_bonus: s.highest_sun_enchant_bonus,
            active_quest: resolved_quest.clone(),
            target_enemy_school: s.target_enemy_school,
            ..Default::default()
        };

        let sup = ProgressionSupervisor::default();
        let sup_dec = sup.evaluate(&sup_ctx);
        match sup_dec.action {
            ProgressionAction::AwaitResourceEvidence => AutopilotDecision {
                crown_blocked: false,
                engagement_held: true,
                resolved_quest,
                action: AutopilotTickAction::WaitForTransition {
                    reason: "vitals-unreadable-engagement-hold".to_string(),
                },
                rationale: sup_dec.rationale,
            },
            ProgressionAction::DivertToInventoryCleanup { .. } => AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::DivertToInventoryCleanup {
                    reason: sup_dec.rationale.clone(),
                },
                rationale: sup_dec.rationale,
            },
            ProgressionAction::DivertToGoldSink { .. } => AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::DivertToGoldSink {
                    reason: sup_dec.rationale.clone(),
                },
                rationale: sup_dec.rationale,
            },
            ProgressionAction::SwapDeckProfile { to, .. } => AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::SwapDeckProfile {
                    target_tag: to,
                    reason: sup_dec.rationale.clone(),
                },
                rationale: sup_dec.rationale,
            },
            ProgressionAction::TakeMilestoneDetour { milestone, .. } => AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::TakeMilestoneDetour {
                    milestone: format!("{milestone:?}"),
                },
                rationale: sup_dec.rationale,
            },
            ProgressionAction::EnterSigilInstance { target, .. } => {
                if vitals.is_none() {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: true,
                        resolved_quest,
                        action: AutopilotTickAction::WaitForTransition {
                            reason: "vitals-unreadable-engagement-hold".to_string(),
                        },
                        rationale: format!(
                            "Health or mana gauge is unread; holding sigil entry for '{target}'."
                        ),
                    };
                }
                AutopilotDecision {
                    crown_blocked: false,
                    engagement_held: false,
                    resolved_quest,
                    action: AutopilotTickAction::EnterDungeonSigil {
                        target_name: target,
                        key: "X".to_string(),
                    },
                    rationale: sup_dec.rationale,
                }
            }
            ProgressionAction::EngageQuestMobs {
                target_mob, zone, ..
            } => {
                if vitals.is_none() {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: true,
                        resolved_quest,
                        action: AutopilotTickAction::WaitForTransition {
                            reason: "vitals-unreadable-engagement-hold".to_string(),
                        },
                        rationale: format!(
                            "Health or mana gauge is unread; holding mob engagement for '{target_mob}'."
                        ),
                    };
                }
                AutopilotDecision {
                    crown_blocked: false,
                    engagement_held: false,
                    resolved_quest,
                    action: AutopilotTickAction::EngageQuestMob {
                        target_mob,
                        goal_zone: zone,
                    },
                    rationale: sup_dec.rationale,
                }
            }
            ProgressionAction::NavigateAndInteract {
                target,
                zone,
                archetype,
            } => AutopilotDecision {
                crown_blocked: false,
                engagement_held: false,
                resolved_quest,
                action: AutopilotTickAction::MoveOrNavigateToQuest {
                    goal_zone: zone,
                    target_name: target,
                    archetype: format!("{archetype:?}"),
                    interact_ready: s
                        .interact_prompt_text
                        .as_deref()
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .is_some_and(|prompt| {
                            vitals.is_some() || is_safe_unread_interact_prompt(prompt)
                        }),
                },
                rationale: sup_dec.rationale,
            },
            _ => {
                // 11. Safe-Hub energy cap fallback -> Side-Activity / Daily Circuit
                let max_e = s.max_energy.max(1) as f64;
                if p.enable_side_activity_fallback
                    && s.is_safe_from_mobs
                    && (s.current_energy as f64 / max_e) >= p.side_activity_energy_ratio
                {
                    return AutopilotDecision {
                        crown_blocked: false,
                        engagement_held: false,
                        resolved_quest,
                        action: AutopilotTickAction::TriggerSideActivityOrDailyCircuit {
                            reason: "No active blocker and energy >= trigger threshold; run safe side activity / daily circuit.".to_string(),
                        },
                        rationale: "Running energy-cap safe-hub side activity / daily circuit."
                            .to_string(),
                    };
                }

                AutopilotDecision {
                    crown_blocked: false,
                    engagement_held: false,
                    resolved_quest,
                    action: AutopilotTickAction::IdleReady {
                        reason: "awaiting-quest-or-combat-event".to_string(),
                    },
                    rationale: "All safety checks clear; awaiting next quest or encounter state."
                        .to_string(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quest_to_reagent_to_boss_swap_to_combat_tick_flow() {
        let pack = CombatKnowledgePack::w101_default();
        let topo = WorldTopologyPack::w101_default();

        // 1. Out of combat with safe rare reagent nearby -> harvests reagent first
        let mut req = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                wizard_level: 32,
                wizard_school: MagicSchool::Fire,
                health_ratio: Some(0.95),
                mana_ratio: Some(0.90),
                current_zone: "WATERWORKS".to_string(),
                quest_tracker_line: Some("Defeat Luska Charmbeak in Waterworks".to_string()),
                active_boss_name: Some("Luska Charmbeak".to_string()),
                active_deck_tag: DeckProfileTag::MobAoE,
                is_safe_from_mobs: true,
                nearby_collectible: Some(NearbyWorldCollectible {
                    name: "Deep Mushroom".to_string(),
                    distance: 22.0,
                    nearest_hostile_distance: 45.0,
                }),
                ..Default::default()
            },
            policy: AutopilotPolicy::default(),
        };
        let dec1 = AutopilotOrchestrator::evaluate_tick(&req, &pack, &topo);
        assert!(matches!(
            dec1.action,
            AutopilotTickAction::HarvestSafeReagentOrChest { .. }
        ));

        // 2. Clear reagent, hostile mob closer or gone, known boss Luska Charmbeak + MobAoE deck -> swaps to BossFeint
        req.snapshot.nearby_collectible = None;
        let dec2 = AutopilotOrchestrator::evaluate_tick(&req, &pack, &topo);
        assert!(matches!(
            dec2.action,
            AutopilotTickAction::SwapDeckProfile {
                target_tag: DeckProfileTag::BossFeint,
                ..
            }
        ));

        // 3. Pulled into combat with read vitals + Pet Will-Cast + TC draw -> executes combat battle turn
        req.snapshot.active_deck_tag = DeckProfileTag::BossFeint;
        req.snapshot.in_combat = true;
        req.snapshot.pet_will_cast_ready = true;
        req.snapshot.tc_draw_recommended = true;
        let dec3 = AutopilotOrchestrator::evaluate_tick(&req, &pack, &topo);
        assert!(!dec3.engagement_held);
        assert!(matches!(
            dec3.action,
            AutopilotTickAction::ExecuteCombatBattleTurn {
                prefer_pet_will_cast: true,
                prefer_tc_sideboard: true,
            }
        ));
    }

    #[test]
    fn crown_block_low_vitals_and_cantrip_chest_gating() {
        let pack = CombatKnowledgePack::w101_default();
        let topo = WorldTopologyPack::w101_default();

        // Low HP + read mana + 0 potions -> Commons refill detour
        let req_low = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                health_ratio: Some(0.42),
                mana_ratio: Some(0.85),
                potions_available: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(matches!(
            AutopilotOrchestrator::evaluate_tick(&req_low, &pack, &topo).action,
            AutopilotTickAction::DivertToCommonsRefill { .. }
        ));

        // Solo Cantrip Chest nearby with enough cantrip energy -> OpenCantripChest
        let req_cantrip = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                cantrip_energy: 25,
                nearby_cantrip_chest: Some(NearbyCantripChest {
                    chest_type: CantripChestType::Solo,
                    distance: 85.0,
                    allies_present: 0,
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(matches!(
            AutopilotOrchestrator::evaluate_tick(&req_cantrip, &pack, &topo).action,
            AutopilotTickAction::OpenCantripChest {
                chest_type: CantripChestType::Solo,
                ..
            }
        ));

        // Crown Shop prompt overrides everything (even unread vitals + in_combat)
        let req_crown = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                active_ui_prompt_text: Some("Buy Henchman for 150 Crowns?".to_string()),
                in_combat: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let dec_crown = AutopilotOrchestrator::evaluate_tick(&req_crown, &pack, &topo);
        assert!(dec_crown.crown_blocked);
        assert!(matches!(
            dec_crown.action,
            AutopilotTickAction::AbortCrownPrompt { .. }
        ));
    }

    #[test]
    fn unread_vitals_hold_combat_and_engagement_while_allowing_safe_roaming() {
        let pack = CombatKnowledgePack::w101_default();
        let topo = WorldTopologyPack::w101_default();

        // 1. Default JSON without health_ratio/mana_ratio deserializes as None (unread, never 1.0).
        let parsed: AutopilotTickRequest =
            serde_json::from_str(r#"{"snapshot":{"in_combat":true}}"#).expect("json");
        assert_eq!(parsed.snapshot.health_ratio, None);
        assert_eq!(parsed.snapshot.mana_ratio, None);
        let dec_combat = AutopilotOrchestrator::evaluate_tick(&parsed, &pack, &topo);
        assert!(dec_combat.engagement_held);
        assert!(matches!(
            dec_combat.action,
            AutopilotTickAction::WaitForTransition { ref reason }
                if reason == "vitals-unreadable-combat-hold"
        ));

        // 2. Partial vitals (only health read, mana missing) still holds combat & mob engagement.
        let req_mob = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                wizard_level: 10,
                wizard_school: MagicSchool::Fire,
                health_ratio: Some(0.95),
                mana_ratio: None,
                current_zone: "UNICORN_WAY".to_string(),
                quest_tracker_line: Some("Defeat Lost Souls in Unicorn Way".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        let dec_mob = AutopilotOrchestrator::evaluate_tick(&req_mob, &pack, &topo);
        assert!(dec_mob.engagement_held);
        assert!(matches!(
            dec_mob.action,
            AutopilotTickAction::WaitForTransition { ref reason }
                if reason == "vitals-unreadable-engagement-hold"
        ));

        // 3. Boss sigil entry holds when vitals are unread.
        let req_sigil = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                wizard_level: 10,
                wizard_school: MagicSchool::Fire,
                active_deck_tag: DeckProfileTag::BossFeint,
                current_zone: "TRITON_AVENUE".to_string(),
                active_quest: Some(W101QuestFact {
                    quest_title: "Haunted Tower".to_string(),
                    is_mainline: true,
                    archetype: QuestArchetype::BossSigilInstance,
                    target_entity_or_landmark: "Harvest Lord".to_string(),
                    target_zone: "TRITON_AVENUE".to_string(),
                    current_count: 0,
                    required_count: 1,
                    fallback_bearing_deg: None,
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        let dec_sigil = AutopilotOrchestrator::evaluate_tick(&req_sigil, &pack, &topo);
        assert!(dec_sigil.engagement_held, "{dec_sigil:?}");
        assert!(matches!(
            dec_sigil.action,
            AutopilotTickAction::WaitForTransition { ref reason }
                if reason == "vitals-unreadable-engagement-hold"
        ));

        // 3b. Dungeon floor encounter pull also holds when vitals are unread.
        let req_dungeon = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                wizard_level: 10,
                wizard_school: MagicSchool::Fire,
                in_dungeon_instance: true,
                dungeon_name: Some("Haunted Tower".to_string()),
                current_dungeon_floor: 0,
                total_dungeon_floors: 2,
                current_dungeon_floor_cleared: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let dec_dungeon = AutopilotOrchestrator::evaluate_tick(&req_dungeon, &pack, &topo);
        assert!(dec_dungeon.engagement_held, "{dec_dungeon:?}");
        assert!(matches!(
            dec_dungeon.action,
            AutopilotTickAction::WaitForTransition { ref reason }
                if reason == "vitals-unreadable-engagement-hold"
        ));

        // 4. Safe roaming (Talk to NPC) works while unread, allowing X on Talk prompts but NOT unclassified prompts.
        let mut req_roam = AutopilotTickRequest {
            snapshot: AutopilotStateSnapshot {
                wizard_level: 10,
                wizard_school: MagicSchool::Fire,
                current_zone: "COMMONS".to_string(),
                quest_tracker_line: Some("Talk to Merle Ambrose in The Commons".to_string()),
                interact_prompt_text: Some("Press X to Enter Dungeon".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        let dec_roam_unclassified = AutopilotOrchestrator::evaluate_tick(&req_roam, &pack, &topo);
        assert!(!dec_roam_unclassified.engagement_held);
        assert!(
            matches!(
                dec_roam_unclassified.action,
                AutopilotTickAction::MoveOrNavigateToQuest {
                    interact_ready: false,
                    ..
                }
            ),
            "{dec_roam_unclassified:?}"
        );

        req_roam.snapshot.interact_prompt_text =
            Some("Press X to Talk to Merle Ambrose".to_string());
        let dec_roam_talk = AutopilotOrchestrator::evaluate_tick(&req_roam, &pack, &topo);
        assert!(matches!(
            dec_roam_talk.action,
            AutopilotTickAction::MoveOrNavigateToQuest {
                interact_ready: true,
                ..
            }
        ));
    }

    #[test]
    fn an_omitted_safety_flag_does_not_read_as_safe() {
        let omitted: AutopilotStateSnapshot = serde_json::from_str("{}").expect("json");
        assert!(!omitted.is_safe_from_mobs);
        let stated: AutopilotStateSnapshot =
            serde_json::from_str(r#"{"is_safe_from_mobs":true}"#).expect("json");
        assert!(stated.is_safe_from_mobs);
    }
}
