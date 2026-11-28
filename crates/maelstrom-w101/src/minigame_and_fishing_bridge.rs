//! `minigame_and_fishing_bridge`: JSON-serializable bridge over `silver_chest_orchestrator`,
//! `minigame_domain`, and `fishing_domain` for FFI and `MaelstromCapabilityRouter` (`chest.solve` & `fishing.evaluate`).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::fishing_domain::{CastPlanner, FishEntity, FishSchool, PondSurface, Vector3D};
use crate::minigame_domain::{
    solve_catch_a_key_step, CatchAKeyAction, CatchAKeyFallingItem, SilverChestPuzzleType,
};
use crate::silver_chest_orchestrator::ShockALockState;

fn default_max_chest_failures() -> u32 {
    2
}

fn default_basket_half_width() -> f64 {
    0.08
}

fn default_lure_energy_cost() -> u32 {
    3
}

fn default_flight_time_s() -> f64 {
    0.65
}

fn default_lead_distance() -> f64 {
    25.0
}

/// Single tile click instruction in a solved `ShockALock` circuit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShockALockClickStep {
    pub row: usize,
    pub col: usize,
    pub clicks: u8,
}

/// Unified Silver Chest puzzle evaluation request (`chest.solve`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SilverChestSolveRequest {
    pub puzzle_type: SilverChestPuzzleType,
    pub failures_so_far: u32,
    #[serde(default = "default_max_chest_failures")]
    pub max_failures: u32,
    pub reward_dialog_open: bool,
    pub shock_a_lock: Option<ShockALockState>,
    pub basket_x: f64,
    #[serde(default = "default_basket_half_width")]
    pub basket_half_width: f64,
    pub falling_items: Vec<CatchAKeyFallingItem>,
}

impl Default for SilverChestSolveRequest {
    fn default() -> Self {
        Self {
            puzzle_type: SilverChestPuzzleType::ShockALock,
            failures_so_far: 0,
            max_failures: 2,
            reward_dialog_open: false,
            shock_a_lock: None,
            basket_x: 0.5,
            basket_half_width: 0.08,
            falling_items: Vec::new(),
        }
    }
}

/// Concrete bounded Silver Chest action plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SilverChestSolvePlan {
    AbortChestCooldown {
        dismiss_key: String,
        reason: String,
    },
    DismissChestReward {
        key: String,
    },
    RotateShockALockTiles {
        steps: Vec<ShockALockClickStep>,
    },
    CircuitAlreadyComplete,
    SteerCatchAKeyBasket {
        action: CatchAKeyAction,
        key_to_hold: Option<String>,
    },
    AccelerateLavaFlow {
        key: String,
    },
    UnsolvableGrid {
        dismiss_key: String,
    },
}

/// Evaluates a Silver Chest puzzle snapshot into a bounded actuation plan.
pub fn evaluate_silver_chest(req: &SilverChestSolveRequest) -> SilverChestSolvePlan {
    if req.reward_dialog_open {
        return SilverChestSolvePlan::DismissChestReward {
            key: "SPACE".to_string(),
        };
    }

    if req.failures_so_far >= req.max_failures {
        return SilverChestSolvePlan::AbortChestCooldown {
            dismiss_key: "ESCAPE".to_string(),
            reason: format!(
                "Silver chest failure cap reached ({}/{}); aborting to cooldown",
                req.failures_so_far, req.max_failures
            ),
        };
    }

    match req.puzzle_type {
        SilverChestPuzzleType::ShockALock => {
            let Some(ref grid) = req.shock_a_lock else {
                return SilverChestSolvePlan::UnsolvableGrid {
                    dismiss_key: "ESCAPE".to_string(),
                };
            };
            if grid.is_circuit_complete() {
                return SilverChestSolvePlan::CircuitAlreadyComplete;
            }
            match grid.solve_circuit() {
                Some(raw_steps) => {
                    let steps = raw_steps
                        .into_iter()
                        .filter(|&(_, clicks)| clicks > 0)
                        .map(|((row, col), clicks)| ShockALockClickStep { row, col, clicks })
                        .collect();
                    SilverChestSolvePlan::RotateShockALockTiles { steps }
                }
                None => SilverChestSolvePlan::UnsolvableGrid {
                    dismiss_key: "ESCAPE".to_string(),
                },
            }
        }
        SilverChestPuzzleType::CatchAKey | SilverChestPuzzleType::LemuriaFallingObject => {
            let act = solve_catch_a_key_step(
                req.basket_x.clamp(0.0, 1.0),
                &req.falling_items,
                req.basket_half_width.max(0.02),
            );
            let key = match act {
                CatchAKeyAction::MoveLeft => Some("A".to_string()),
                CatchAKeyAction::MoveRight => Some("D".to_string()),
                CatchAKeyAction::Stay => None,
            };
            SilverChestSolvePlan::SteerCatchAKeyBasket {
                action: act,
                key_to_hold: key,
            }
        }
        SilverChestPuzzleType::LavaLock => SilverChestSolvePlan::AccelerateLavaFlow {
            key: "SPACE".to_string(),
        },
        SilverChestPuzzleType::PicturePuzzle => SilverChestSolvePlan::AbortChestCooldown {
            dismiss_key: "ESCAPE".to_string(),
            reason: "PicturePuzzle deferred by policy".to_string(),
        },
    }
}

/// Request payload for `fishing.evaluate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FishingStepRequest {
    pub now_ms: f64,
    pub current_energy: u32,
    #[serde(default = "default_lure_energy_cost")]
    pub lure_energy_cost: u32,
    pub lure_slot_index: usize,
    pub lure_armed: bool,
    pub waiting_for_bite: bool,
    pub splash_cue_timestamp_ms: Option<f64>,
    pub reward_dialog_open: bool,
    pub preferred_school: Option<FishSchool>,
    pub pond: PondSurface,
    pub observed_fish: Vec<FishEntity>,
    #[serde(default = "default_flight_time_s")]
    pub flight_time_s: f64,
    #[serde(default = "default_lead_distance")]
    pub lead_distance: f64,
}

impl Default for FishingStepRequest {
    fn default() -> Self {
        Self {
            now_ms: 1000.0,
            current_energy: 50,
            lure_energy_cost: 3,
            lure_slot_index: 0,
            lure_armed: false,
            waiting_for_bite: false,
            splash_cue_timestamp_ms: None,
            reward_dialog_open: false,
            preferred_school: None,
            pond: PondSurface::commons_pond(),
            observed_fish: Vec::new(),
            flight_time_s: 0.65,
            lead_distance: 25.0,
        }
    }
}

/// Concrete bounded fishing action emitted by `evaluate_fishing_step`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FishingStepDecision {
    DismissCatchReward {
        key: String,
    },
    StrikeBobber {
        key: String,
        reflex_latency_ms: f64,
        within_150ms_sla: bool,
    },
    HoldWaitingForBite,
    HaltEnergyDepleted {
        energy_available: u32,
        energy_needed: u32,
    },
    ArmLure {
        hotbar_key: String,
    },
    CastBobber {
        target_fish_id: Option<u64>,
        cast_world_xyz: (f64, f64, f64),
    },
}

/// Evaluates an acoustic/kinematic fishing step under strict energy and reflex bounds.
pub fn evaluate_fishing_step(req: &FishingStepRequest) -> FishingStepDecision {
    if req.reward_dialog_open {
        return FishingStepDecision::DismissCatchReward {
            key: "X".to_string(),
        };
    }

    if req.waiting_for_bite {
        if let Some(splash_ms) = req.splash_cue_timestamp_ms {
            let latency = (req.now_ms - splash_ms).max(0.0);
            return FishingStepDecision::StrikeBobber {
                key: "SPACE".to_string(),
                reflex_latency_ms: latency,
                within_150ms_sla: latency <= 150.0,
            };
        }
        return FishingStepDecision::HoldWaitingForBite;
    }

    if req.current_energy < req.lure_energy_cost {
        return FishingStepDecision::HaltEnergyDepleted {
            energy_available: req.current_energy,
            energy_needed: req.lure_energy_cost,
        };
    }

    if !req.lure_armed {
        let slot_num = (req.lure_slot_index + 1).clamp(1, 9);
        return FishingStepDecision::ArmLure {
            hotbar_key: format!("{slot_num}"),
        };
    }

    // Select preferred-school fish if present, otherwise highest-rank observed fish in pond
    let chosen_fish = req
        .observed_fish
        .iter()
        .filter(|f| req.pond.contains_point_2d(&f.position))
        .max_by_key(|f| {
            let school_match = req
                .preferred_school
                .map_or(0u8, |pref| u8::from(f.school == Some(pref)));
            (school_match, f.rank)
        });

    if let Some(fish) = chosen_fish {
        let cast_pt =
            CastPlanner::compute_lead_cast(fish, &req.pond, req.flight_time_s, req.lead_distance);
        FishingStepDecision::CastBobber {
            target_fish_id: Some(fish.id),
            cast_world_xyz: (cast_pt.x, cast_pt.y, cast_pt.z),
        }
    } else {
        let fallback = req.pond.clamp_to_surface(&Vector3D::new(
            req.pond.center.x,
            req.pond.center.y,
            req.pond.water_z,
        ));
        FishingStepDecision::CastBobber {
            target_fish_id: None,
            cast_world_xyz: (fallback.x, fallback.y, fallback.z),
        }
    }
}
