//! `dungeon_instance_conductor`: Multi-floor sigil/dungeon sub-conductor.
//!
//! Governs interior progression once `in_dungeon_instance == true` (e.g. Sunken City,
//! Mount Olympus, Waterworks, Castle Darkmoor):
//! 1. Blocks destructive mid-dungeon `RecallToCommons` detours unless emergency zero-resource flee.
//! 2. Harvests red/blue dungeon hallway wisps before burning limited potion flasks.
//! 3. Auto-swaps `MobAoE` -> `BossFeint` / `SchoolPrism` before boss floors (and back to `MobAoE` on mob floors).
//! 4. Handles dungeon puzzle prompts (braziers, levers, crystals) and multi-floor advancement.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.dungeon.interior-decide",
        inputs: &["dungeon-context"],
        outputs: &["dungeon-action"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Resources,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

use maelstrom_core::goap::DeckProfileTag;

use crate::combat_turn_evaluator::MagicSchool;

/// Wisp kind observed inside a dungeon corridor between rooms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DungeonWispKind {
    Health,
    Mana,
}

/// Complete observed interior state for an active sigil/dungeon instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DungeonInstanceContext {
    pub dungeon_name: String,
    pub current_floor_index: u32,
    pub total_expected_floors: u32,
    pub is_boss_room: bool,
    pub boss_name: Option<String>,
    pub boss_school: Option<MagicSchool>,
    pub wizard_school: MagicSchool,
    pub active_deck_tag: DeckProfileTag,
    pub in_combat: bool,
    pub dialogue_open: bool,
    pub room_puzzle_prompt: Option<String>,
    pub room_cleared: bool,
    pub dungeon_objective_complete: bool,
    /// Observed health ratio in `0.0..=1.0`, or `None` when unread/stale.
    /// Owner 2026-12-03 rule: unread vitals may roam, never engage; never default to full (`1.0`).
    pub health_ratio: Option<f64>,
    /// Observed mana ratio in `0.0..=1.0`, or `None` when unread/stale.
    /// Owner 2026-12-03 rule: unread vitals may roam, never engage; never default to full (`1.0`).
    pub mana_ratio: Option<f64>,
    pub potions_available: u32,
    pub red_wisp_nearby: Option<(f64, f64, f64)>,
    pub blue_wisp_nearby: Option<(f64, f64, f64)>,
    pub quest_arrow_active: bool,
    pub quest_arrow_heading_rad: Option<f64>,
}

impl Default for DungeonInstanceContext {
    fn default() -> Self {
        Self {
            dungeon_name: "Dungeon".to_string(),
            current_floor_index: 0,
            total_expected_floors: 1,
            is_boss_room: false,
            boss_name: None,
            boss_school: None,
            wizard_school: MagicSchool::Fire,
            active_deck_tag: DeckProfileTag::MobAoE,
            in_combat: false,
            dialogue_open: false,
            room_puzzle_prompt: None,
            room_cleared: false,
            dungeon_objective_complete: false,
            health_ratio: None,
            mana_ratio: None,
            potions_available: 2,
            red_wisp_nearby: None,
            blue_wisp_nearby: None,
            quest_arrow_active: false,
            quest_arrow_heading_rad: None,
        }
    }
}

/// Concrete interior dungeon action selected by `DungeonInstanceConductor`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DungeonInstanceAction {
    ExecuteCombatRoom,
    AdvanceDungeonDialogue,
    CollectDungeonWisp {
        kind: DungeonWispKind,
        waypoint: (f64, f64, f64),
    },
    DrinkPotionBeforeRoom,
    SwapDungeonDeck {
        from: DeckProfileTag,
        to: DeckProfileTag,
    },
    SolveRoomPuzzle {
        prompt: String,
    },
    EngageFloorEncounter {
        floor_index: u32,
        is_boss_room: bool,
        target_name: String,
    },
    AdvanceToNextFloor {
        next_floor_index: u32,
    },
    ExitCompletedDungeon,
    /// Health or mana gauge is unread/stale; hold encounter pull until both gauges are observed.
    AwaitVitalsEvidence,
    EmergencyExitDungeon {
        reason: String,
    },
}

/// Decision envelope emitted by `DungeonInstanceConductor::evaluate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DungeonInstanceDecision {
    pub dungeon_name: String,
    pub floor_index: u32,
    pub is_boss_room: bool,
    pub action: DungeonInstanceAction,
    pub rationale: String,
}

/// Stateless interior dungeon arbiter.
pub struct DungeonInstanceConductor;

impl DungeonInstanceConductor {
    /// Returns `Some(r)` only when `ratio` is a finite observed reading in `0.0..=1.0`.
    fn valid_vital_ratio(ratio: Option<f64>) -> Option<f64> {
        ratio.filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
    }

    /// Formats an optional vital ratio for telemetry rationales (`"75%"` vs `"unread"`).
    fn format_vital_pct(ratio: Option<f64>) -> String {
        match ratio {
            Some(v) => format!("{:.0}%", v * 100.0),
            None => "unread".to_string(),
        }
    }

    pub fn evaluate(ctx: &DungeonInstanceContext) -> DungeonInstanceDecision {
        let effective_boss_room = ctx.is_boss_room
            || ctx.boss_name.is_some()
            || (ctx.total_expected_floors > 0
                && ctx.current_floor_index + 1 >= ctx.total_expected_floors);
        let observed_hp = Self::valid_vital_ratio(ctx.health_ratio);
        let observed_mp = Self::valid_vital_ratio(ctx.mana_ratio);
        let both_vitals_read = observed_hp.is_some() && observed_mp.is_some();

        // 1. Active combat inside the dungeon always takes priority.
        if ctx.in_combat {
            return DungeonInstanceDecision {
                dungeon_name: ctx.dungeon_name.clone(),
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                action: DungeonInstanceAction::ExecuteCombatRoom,
                rationale: format!(
                    "Active dungeon combat on floor {} of '{}'",
                    ctx.current_floor_index + 1,
                    ctx.dungeon_name
                ),
            };
        }

        // 2. Active NPC/boss pre-fight or post-fight dialogue.
        if ctx.dialogue_open {
            return DungeonInstanceDecision {
                dungeon_name: ctx.dungeon_name.clone(),
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                action: DungeonInstanceAction::AdvanceDungeonDialogue,
                rationale: "Advancing interior dungeon dialogue".to_string(),
            };
        }

        // 3. Dungeon objective fully cleared -> exit cleanly!
        if ctx.dungeon_objective_complete {
            return DungeonInstanceDecision {
                dungeon_name: ctx.dungeon_name.clone(),
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                action: DungeonInstanceAction::ExitCompletedDungeon,
                rationale: format!(
                    "Dungeon '{}' objective satisfied -> exiting instance",
                    ctx.dungeon_name
                ),
            };
        }

        // 4. Harvest hallway wisps between rooms BEFORE spending scarce potion flasks!
        // Evaluate only observed gauges so unread vitals never trigger spurious wisp/potion actions.
        if let Some(hp) = observed_hp.filter(|v| *v < 0.80) {
            if let Some(coords) = ctx.red_wisp_nearby {
                return DungeonInstanceDecision {
                    dungeon_name: ctx.dungeon_name.clone(),
                    floor_index: ctx.current_floor_index,
                    is_boss_room: effective_boss_room,
                    action: DungeonInstanceAction::CollectDungeonWisp {
                        kind: DungeonWispKind::Health,
                        waypoint: coords,
                    },
                    rationale: format!(
                        "Health {:.0}% < 80% -> collecting dungeon red health wisp before next pull",
                        hp * 100.0
                    ),
                };
            }
        }
        if let Some(mp) = observed_mp.filter(|v| *v < 0.65) {
            if let Some(coords) = ctx.blue_wisp_nearby {
                return DungeonInstanceDecision {
                    dungeon_name: ctx.dungeon_name.clone(),
                    floor_index: ctx.current_floor_index,
                    is_boss_room: effective_boss_room,
                    action: DungeonInstanceAction::CollectDungeonWisp {
                        kind: DungeonWispKind::Mana,
                        waypoint: coords,
                    },
                    rationale: format!(
                        "Mana {:.0}% < 65% -> collecting dungeon blue mana wisp before next pull",
                        mp * 100.0
                    ),
                };
            }
        }

        // 5. Critical low vitals with no wisps: drink potion if available, else emergency exit.
        if observed_hp.is_some_and(|v| v < 0.35) || observed_mp.is_some_and(|v| v < 0.15) {
            if ctx.potions_available > 0 {
                return DungeonInstanceDecision {
                    dungeon_name: ctx.dungeon_name.clone(),
                    floor_index: ctx.current_floor_index,
                    is_boss_room: effective_boss_room,
                    action: DungeonInstanceAction::DrinkPotionBeforeRoom,
                    rationale: format!(
                        "Vitals low (HP {}, Mana {}) with no wisps -> consuming potion flask",
                        Self::format_vital_pct(observed_hp),
                        Self::format_vital_pct(observed_mp)
                    ),
                };
            }
            if observed_hp.is_some_and(|v| v < 0.15) || observed_mp.is_some_and(|v| v < 0.05) {
                return DungeonInstanceDecision {
                    dungeon_name: ctx.dungeon_name.clone(),
                    floor_index: ctx.current_floor_index,
                    is_boss_room: effective_boss_room,
                    action: DungeonInstanceAction::EmergencyExitDungeon {
                        reason: "Zero potions and critically depleted vitals inside dungeon"
                            .to_string(),
                    },
                    rationale:
                        "Emergency dungeon abort: critically low vitals with 0 potions and no wisps"
                            .to_string(),
                };
            }
        }

        // 6. Current room cleared -> advance to next floor/corridor!
        if ctx.room_cleared {
            let next_floor = ctx.current_floor_index + 1;
            return DungeonInstanceDecision {
                dungeon_name: ctx.dungeon_name.clone(),
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                action: DungeonInstanceAction::AdvanceToNextFloor {
                    next_floor_index: next_floor,
                },
                rationale: format!(
                    "Floor {} cleared -> advancing to floor {} in '{}'",
                    ctx.current_floor_index + 1,
                    next_floor + 1,
                    ctx.dungeon_name
                ),
            };
        }

        // 7. Interactive dungeon puzzle (levers, braziers, crystals) blocking room progress.
        if let Some(ref prompt) = ctx.room_puzzle_prompt {
            if !prompt.trim().is_empty() {
                return DungeonInstanceDecision {
                    dungeon_name: ctx.dungeon_name.clone(),
                    floor_index: ctx.current_floor_index,
                    is_boss_room: effective_boss_room,
                    action: DungeonInstanceAction::SolveRoomPuzzle {
                        prompt: prompt.clone(),
                    },
                    rationale: format!("Solving dungeon room puzzle prompt '{prompt}'"),
                };
            }
        }

        // 8. Pre-pull deck profile alignment (MobAoE on minion floors vs. BossFeint/SchoolPrism on boss floor).
        let desired_deck = if effective_boss_room {
            if ctx.boss_school == Some(ctx.wizard_school) {
                DeckProfileTag::SchoolPrism
            } else {
                DeckProfileTag::BossFeint
            }
        } else {
            DeckProfileTag::MobAoE
        };

        if ctx.active_deck_tag != desired_deck {
            return DungeonInstanceDecision {
                dungeon_name: ctx.dungeon_name.clone(),
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                action: DungeonInstanceAction::SwapDungeonDeck {
                    from: ctx.active_deck_tag,
                    to: desired_deck,
                },
                rationale: format!(
                    "Swapping deck {:?} -> {:?} before {} floor {}",
                    ctx.active_deck_tag,
                    desired_deck,
                    if effective_boss_room {
                        "boss"
                    } else {
                        "minion"
                    },
                    ctx.current_floor_index + 1
                ),
            };
        }

        // 9. Engage current floor encounter!
        // Owner 2026-12-03 rule: unread vitals may roam, never engage.
        if !both_vitals_read {
            return DungeonInstanceDecision {
                dungeon_name: ctx.dungeon_name.clone(),
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                action: DungeonInstanceAction::AwaitVitalsEvidence,
                rationale: format!(
                    "Health or mana gauge is unread; holding encounter pull on floor {} of '{}'",
                    ctx.current_floor_index + 1,
                    ctx.dungeon_name
                ),
            };
        }
        let target_name = ctx.boss_name.clone().unwrap_or_else(|| {
            format!("{} Floor {}", ctx.dungeon_name, ctx.current_floor_index + 1)
        });
        DungeonInstanceDecision {
            dungeon_name: ctx.dungeon_name.clone(),
            floor_index: ctx.current_floor_index,
            is_boss_room: effective_boss_room,
            action: DungeonInstanceAction::EngageFloorEncounter {
                floor_index: ctx.current_floor_index,
                is_boss_room: effective_boss_room,
                target_name,
            },
            rationale: format!(
                "Engaging {} floor {} in '{}'",
                if effective_boss_room {
                    "boss"
                } else {
                    "minion"
                },
                ctx.current_floor_index + 1,
                ctx.dungeon_name
            ),
        }
    }
}
