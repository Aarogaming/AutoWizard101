//! `dungeon_instance_conductor`: Multi-floor sigil/dungeon sub-conductor.
//!
//! Governs interior progression once `in_dungeon_instance == true` (e.g. Sunken City,
//! Mount Olympus, Waterworks, Castle Darkmoor):
//! 1. Blocks destructive mid-dungeon `RecallToCommons` detours unless emergency zero-resource flee.
//! 2. Harvests red/blue dungeon hallway wisps before burning limited potion flasks.
//! 3. Auto-swaps `MobAoE` -> `BossFeint` / `SchoolPrism` before boss floors (and back to `MobAoE` on mob floors).
//! 4. Handles dungeon puzzle prompts (braziers, levers, crystals) and multi-floor advancement.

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
    pub health_ratio: f64,
    pub mana_ratio: f64,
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
            health_ratio: 1.0,
            mana_ratio: 1.0,
            potions_available: 2,
            red_wisp_nearby: None,
            blue_wisp_nearby: None,
            quest_arrow_active: true,
            quest_arrow_heading_rad: Some(0.0),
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
    pub fn evaluate(ctx: &DungeonInstanceContext) -> DungeonInstanceDecision {
        let effective_boss_room = ctx.is_boss_room
            || ctx.boss_name.is_some()
            || (ctx.total_expected_floors > 0
                && ctx.current_floor_index + 1 >= ctx.total_expected_floors);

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
        if ctx.health_ratio < 0.80 {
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
                        ctx.health_ratio * 100.0
                    ),
                };
            }
        }
        if ctx.mana_ratio < 0.65 {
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
                        ctx.mana_ratio * 100.0
                    ),
                };
            }
        }

        // 5. Critical low vitals with no wisps: drink potion if available, else emergency exit.
        if ctx.health_ratio < 0.35 || ctx.mana_ratio < 0.15 {
            if ctx.potions_available > 0 {
                return DungeonInstanceDecision {
                    dungeon_name: ctx.dungeon_name.clone(),
                    floor_index: ctx.current_floor_index,
                    is_boss_room: effective_boss_room,
                    action: DungeonInstanceAction::DrinkPotionBeforeRoom,
                    rationale: format!(
                        "Vitals low (HP {:.0}%, Mana {:.0}%) with no wisps -> consuming potion flask",
                        ctx.health_ratio * 100.0,
                        ctx.mana_ratio * 100.0
                    ),
                };
            }
            if ctx.health_ratio < 0.15 || ctx.mana_ratio < 0.05 {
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
