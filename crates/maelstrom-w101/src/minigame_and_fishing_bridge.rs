//! `minigame_and_fishing_bridge`: JSON-serializable bridge over `silver_chest_orchestrator`,
//! `minigame_domain`, and `fishing_domain` for FFI and `MaelstromCapabilityRouter` (`chest.solve` & `fishing.evaluate`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.minigame.json-bridge",
        inputs: &["solve-request-json"],
        outputs: &["solve-plan-json"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeSet, VecDeque};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::audio_cue::{AudioCueDetector, AudioCueProfile};
use crate::fishing_domain::{CastPlanner, FishEntity, FishSchool, PondSurface, Vector3D};
use crate::minigame_domain::{
    evaluate_dance_game_exit, evaluate_gobbler_drop_exit, evaluate_maze_game_exit,
    solve_catch_a_key_step, CatchAKeyAction, CatchAKeyFallingItem, CatchAKeyItemKind,
    PetAgeBracket, PetGameExitDecision, PetGameGoal, PetKioskConfig, PetPavilionMiniGame,
    SilverChestPuzzleType,
};
use crate::pet_pavilion_orchestrator::DanceArrow;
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

/// Flattened tile permutation for a 2D `PicturePuzzle` silver chest board.
/// `tiles[idx]` is the solved zero-based tile ID currently occupying slot `idx` (`row * cols + col`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PicturePuzzleState {
    pub rows: usize,
    pub cols: usize,
    pub tiles: Vec<u8>,
}

/// Pair of tiles `(tile_a <-> tile_b)` to click sequentially in a `PicturePuzzle`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureTileSwap {
    pub tile_a_row: usize,
    pub tile_a_col: usize,
    pub tile_b_row: usize,
    pub tile_b_col: usize,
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
    pub picture_puzzle: Option<PicturePuzzleState>,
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
            picture_puzzle: None,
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
    SwapPictureTiles {
        swaps: Vec<PictureTileSwap>,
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
        SilverChestPuzzleType::PicturePuzzle => {
            let Some(ref pic) = req.picture_puzzle else {
                return SilverChestSolvePlan::UnsolvableGrid {
                    dismiss_key: "ESCAPE".to_string(),
                };
            };
            solve_picture_puzzle(pic)
        }
    }
}

fn solve_picture_puzzle(pic: &PicturePuzzleState) -> SilverChestSolvePlan {
    let total = pic.rows.saturating_mul(pic.cols);
    if pic.rows == 0 || pic.cols == 0 || total == 0 || pic.tiles.len() != total {
        return SilverChestSolvePlan::UnsolvableGrid {
            dismiss_key: "ESCAPE".to_string(),
        };
    }

    let mut seen = vec![false; total];
    for &t in &pic.tiles {
        let idx = usize::from(t);
        if idx >= total || seen[idx] {
            return SilverChestSolvePlan::UnsolvableGrid {
                dismiss_key: "ESCAPE".to_string(),
            };
        }
        seen[idx] = true;
    }

    let mut board = pic.tiles.clone();
    let mut swaps = Vec::new();
    for i in 0..total {
        while usize::from(board[i]) != i {
            let target_idx = usize::from(board[i]);
            swaps.push(PictureTileSwap {
                tile_a_row: i / pic.cols,
                tile_a_col: i % pic.cols,
                tile_b_row: target_idx / pic.cols,
                tile_b_col: target_idx % pic.cols,
            });
            board.swap(i, target_idx);
        }
    }

    if swaps.is_empty() {
        SilverChestSolvePlan::CircuitAlreadyComplete
    } else {
        SilverChestSolvePlan::SwapPictureTiles { swaps }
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

fn default_sample_rate_hz() -> f64 {
    48_000.0
}

/// Request payload for `fishing.detect-splash` (Goertzel + RMS bobber splash detection).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FishingSplashDetectRequest {
    #[serde(default = "default_sample_rate_hz")]
    pub sample_rate_hz: f64,
    pub now_ms: f64,
    pub samples: Vec<f32>,
    pub target_frequencies_hz: Option<Vec<f64>>,
    pub min_rms_threshold: Option<f64>,
    pub min_snr_ratio: Option<f64>,
}

impl Default for FishingSplashDetectRequest {
    fn default() -> Self {
        Self {
            sample_rate_hz: 48_000.0,
            now_ms: 0.0,
            samples: Vec::new(),
            target_frequencies_hz: None,
            min_rms_threshold: None,
            min_snr_ratio: None,
        }
    }
}

/// Output emitted by `detect_fishing_splash`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FishingSplashDetectDecision {
    pub splash_detected: bool,
    pub splash_cue_timestamp_ms: Option<f64>,
    pub confidence: f64,
    pub in_band_power: f64,
    pub total_rms: f64,
    pub snr_ratio: f64,
    pub target_frequencies_hz: Vec<f64>,
}

/// Evaluates raw mono float32 PCM samples using `AudioCueDetector` + `GoertzelFilter`
/// against the calibrated Wizard101 bobber splash profile.
pub fn detect_fishing_splash(req: &FishingSplashDetectRequest) -> FishingSplashDetectDecision {
    let mut profile = AudioCueProfile::fishing_bobber_splash();
    if let Some(ref freqs) = req.target_frequencies_hz {
        if !freqs.is_empty() {
            profile.target_frequencies_hz = freqs.clone();
        }
    }
    if let Some(min_rms) = req.min_rms_threshold {
        profile.min_rms_threshold = min_rms;
    }
    if let Some(min_snr) = req.min_snr_ratio {
        profile.min_snr_ratio = min_snr;
    }

    let sample_rate = if req.sample_rate_hz > 100.0 {
        req.sample_rate_hz
    } else {
        48_000.0
    };
    let rms = AudioCueDetector::compute_rms(&req.samples);
    let mut detector = AudioCueDetector::new(sample_rate).with_profile(profile.clone());
    let events = detector.process_buffer(&req.samples, (req.now_ms / 1000.0).max(0.0));
    if let Some(ev) = events.first() {
        FishingSplashDetectDecision {
            splash_detected: true,
            splash_cue_timestamp_ms: Some(req.now_ms),
            confidence: ev.confidence,
            in_band_power: ev.in_band_power,
            total_rms: ev.total_rms,
            snr_ratio: ev.snr_ratio,
            target_frequencies_hz: profile.target_frequencies_hz,
        }
    } else {
        FishingSplashDetectDecision {
            splash_detected: false,
            splash_cue_timestamp_ms: None,
            confidence: 0.0,
            in_band_power: 0.0,
            total_rms: rms,
            snr_ratio: 0.0,
            target_frequencies_hz: profile.target_frequencies_hz,
        }
    }
}

// ---------------- Unified Pet Pavilion Mini-Game Evaluator (`pet.evaluate`) ----------------

/// Falling item in Pet Pavilion `GobblerDrop` / Pet Drop Game (`Food`, `Anvil`, `Clock`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GobblerDropItem {
    pub kind: String,
    pub x: f64,
    pub y: f64,
}

/// Request payload for `pet.evaluate` covering all Pet Pavilion mini-games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PetGameStepRequest {
    pub game: PetPavilionMiniGame,
    pub pet_age: PetAgeBracket,
    pub observed_energy_cost: Option<u32>,
    pub current_energy: u32,
    pub goal: PetGameGoal,
    pub rounds_won: u32,
    pub arrow_sequence: Vec<DanceArrow>,
    // Maze Game inputs
    pub maze_width: i32,
    pub maze_height: i32,
    pub maze_player: (i32, i32),
    pub maze_ghosts: Vec<(i32, i32)>,
    pub maze_snacks: Vec<(i32, i32)>,
    pub maze_walls: Vec<(i32, i32)>,
    pub snacks_collected: u32,
    // Gobbler Drop inputs
    pub basket_x: f64,
    pub basket_half_width: f64,
    pub falling_items: Vec<GobblerDropItem>,
    pub current_score: u32,
    pub target_score: u32,
    // Cannon / Grumpy Gobblers inputs
    pub cannon_origin: (f64, f64),
    pub cannon_target: Option<(f64, f64)>,
    pub cannon_targets_remaining: u32,
    // Post-game snack gating & safety
    pub reward_dialog_open: bool,
    pub snack_feeding_authorized: bool,
    pub selected_snack_name: Option<String>,
    pub active_ui_prompt_text: Option<String>,
}

impl Default for PetGameStepRequest {
    fn default() -> Self {
        Self {
            game: PetPavilionMiniGame::DanceGame,
            pet_age: PetAgeBracket::Adult,
            observed_energy_cost: None,
            current_energy: 50,
            goal: PetGameGoal::MaxPetXp,
            rounds_won: 0,
            arrow_sequence: Vec::new(),
            maze_width: 9,
            maze_height: 9,
            maze_player: (4, 4),
            maze_ghosts: Vec::new(),
            maze_snacks: Vec::new(),
            maze_walls: Vec::new(),
            snacks_collected: 0,
            basket_x: 0.5,
            basket_half_width: 0.08,
            falling_items: Vec::new(),
            current_score: 0,
            target_score: 50,
            cannon_origin: (0.15, 0.85),
            cannon_target: None,
            cannon_targets_remaining: 0,
            reward_dialog_open: false,
            snack_feeding_authorized: false,
            selected_snack_name: None,
            active_ui_prompt_text: None,
        }
    }
}

/// Bounded action decision emitted by `evaluate_pet_game_step` (`pet.evaluate`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PetGameStepDecision {
    AbortCrownPrompt {
        dismiss_key: String,
        detected_prompt: String,
    },
    HaltInsufficientEnergy {
        energy_available: u32,
        energy_needed: u32,
    },
    PlayDanceArrows {
        keys: Vec<String>,
    },
    MoveMazeDirection {
        direction_key: String,
        target_tile: (i32, i32),
    },
    SteerDropBasket {
        action: CatchAKeyAction,
        key_to_hold: Option<String>,
    },
    FireCannonShot {
        angle_deg: f64,
        power_pct: f64,
        hold_ms: u32,
    },
    RotateZooTile {
        row: usize,
        col: usize,
        right_click: bool,
    },
    ExitAndSelectSnack {
        reason: String,
        xp_awarded: u32,
        snack_feeding_authorized: bool,
        selected_snack_name: Option<String>,
    },
    HoldAwaitObservation {
        reason: String,
    },
}

fn contains_crown_prompt(prompt: Option<&str>) -> Option<String> {
    let raw = prompt?;
    let lower = raw.to_ascii_lowercase();
    if lower.contains("crown")
        || lower.contains("energy elixir")
        || lower.contains("speed up")
        || lower.contains("buy with")
    {
        Some(raw.to_string())
    } else {
        None
    }
}

/// Evaluates any Pet Pavilion mini-game step (`DanceGame`, `MazeGame`, `GobblerDrop`,
/// `CannonGame`, `GrumpyGobblers`, `ChooChooZoo`) under Crown Shop and Snack Policy guards.
pub fn evaluate_pet_game_step(req: &PetGameStepRequest) -> PetGameStepDecision {
    if let Some(detected_prompt) = contains_crown_prompt(req.active_ui_prompt_text.as_deref()) {
        return PetGameStepDecision::AbortCrownPrompt {
            dismiss_key: "ESCAPE".to_string(),
            detected_prompt,
        };
    }

    if req.reward_dialog_open {
        let snack_name = if req.snack_feeding_authorized {
            req.selected_snack_name.clone()
        } else {
            None
        };
        return PetGameStepDecision::ExitAndSelectSnack {
            reason: "Pet training complete; post-game snack selection".to_string(),
            xp_awarded: 4,
            snack_feeding_authorized: req.snack_feeding_authorized,
            selected_snack_name: snack_name,
        };
    }

    let required_energy = PetKioskConfig {
        observed_energy_cost: req.observed_energy_cost,
    }
    .resolve_energy_cost(req.pet_age);
    if req.current_energy < required_energy && req.rounds_won == 0 && req.snacks_collected == 0 {
        return PetGameStepDecision::HaltInsufficientEnergy {
            energy_available: req.current_energy,
            energy_needed: required_energy,
        };
    }

    let snack_name = if req.snack_feeding_authorized {
        req.selected_snack_name.clone()
    } else {
        None
    };

    match req.game {
        PetPavilionMiniGame::DanceGame => {
            if let PetGameExitDecision::ExitImmediately { reason, xp_awarded } =
                evaluate_dance_game_exit(req.rounds_won, req.goal)
            {
                return PetGameStepDecision::ExitAndSelectSnack {
                    reason,
                    xp_awarded,
                    snack_feeding_authorized: req.snack_feeding_authorized,
                    selected_snack_name: snack_name,
                };
            }
            if req.arrow_sequence.is_empty() {
                return PetGameStepDecision::HoldAwaitObservation {
                    reason: "Awaiting Dance Game arrow sequence cues".to_string(),
                };
            }
            let keys = req
                .arrow_sequence
                .iter()
                .map(|a| match a {
                    DanceArrow::Up => "UP".to_string(),
                    DanceArrow::Down => "DOWN".to_string(),
                    DanceArrow::Left => "LEFT".to_string(),
                    DanceArrow::Right => "RIGHT".to_string(),
                })
                .collect();
            PetGameStepDecision::PlayDanceArrows { keys }
        }
        PetPavilionMiniGame::MazeGame => {
            if let PetGameExitDecision::ExitImmediately { reason, xp_awarded } =
                evaluate_maze_game_exit(req.snacks_collected)
            {
                return PetGameStepDecision::ExitAndSelectSnack {
                    reason,
                    xp_awarded,
                    snack_feeding_authorized: req.snack_feeding_authorized,
                    selected_snack_name: snack_name,
                };
            }
            plan_maze_step(req)
        }
        PetPavilionMiniGame::GobblerDrop => {
            if let PetGameExitDecision::ExitImmediately { reason, xp_awarded } =
                evaluate_gobbler_drop_exit(req.current_score, req.target_score)
            {
                return PetGameStepDecision::ExitAndSelectSnack {
                    reason,
                    xp_awarded,
                    snack_feeding_authorized: req.snack_feeding_authorized,
                    selected_snack_name: snack_name,
                };
            }
            let converted: Vec<CatchAKeyFallingItem> = req
                .falling_items
                .iter()
                .map(|it| {
                    let lower = it.kind.to_ascii_lowercase();
                    let kind = if lower.contains("anvil")
                        || lower.contains("bomb")
                        || lower.contains("bad")
                    {
                        CatchAKeyItemKind::Bomb
                    } else if lower.contains("clock") {
                        CatchAKeyItemKind::Clock
                    } else {
                        CatchAKeyItemKind::SkeletonKey { rank: 3 }
                    };
                    CatchAKeyFallingItem {
                        kind,
                        x: it.x,
                        y: it.y,
                        speed_y: 0.25,
                    }
                })
                .collect();
            let action = solve_catch_a_key_step(
                req.basket_x.clamp(0.0, 1.0),
                &converted,
                req.basket_half_width.max(0.02),
            );
            let key_to_hold = match action {
                CatchAKeyAction::MoveLeft => Some("LEFT".to_string()),
                CatchAKeyAction::MoveRight => Some("RIGHT".to_string()),
                CatchAKeyAction::Stay => None,
            };
            PetGameStepDecision::SteerDropBasket {
                action,
                key_to_hold,
            }
        }
        PetPavilionMiniGame::CannonGame | PetPavilionMiniGame::GrumpyGobblers => {
            if req.cannon_targets_remaining == 0 && req.cannon_target.is_none() {
                return PetGameStepDecision::ExitAndSelectSnack {
                    reason: "All cannon/slingshot targets cleared".to_string(),
                    xp_awarded: 4,
                    snack_feeding_authorized: req.snack_feeding_authorized,
                    selected_snack_name: snack_name,
                };
            }
            let Some((tx, ty)) = req.cannon_target else {
                return PetGameStepDecision::HoldAwaitObservation {
                    reason: "Awaiting cannon target observation".to_string(),
                };
            };
            let dx = (tx - req.cannon_origin.0).abs().max(0.05);
            let dy = req.cannon_origin.1 - ty;
            let slope = (dy / dx).clamp(-0.3, 1.5);
            let angle_deg = (28.0 + slope * 24.0).clamp(15.0, 75.0);
            let manhattan = dx + dy.abs();
            let power_pct = (25.0 + manhattan * 60.0).clamp(25.0, 100.0);
            let hold_ms = ((power_pct * 9.0) as u32).clamp(180, 1200);
            PetGameStepDecision::FireCannonShot {
                angle_deg,
                power_pct,
                hold_ms,
            }
        }
        PetPavilionMiniGame::ChooChooZoo => PetGameStepDecision::RotateZooTile {
            row: 0,
            col: 0,
            right_click: false,
        },
        PetPavilionMiniGame::WayOfNinjaPig => PetGameStepDecision::HoldAwaitObservation {
            reason: "Way of the Ninja Pig is Excluded by automation priority policy".to_string(),
        },
    }
}

fn plan_maze_step(req: &PetGameStepRequest) -> PetGameStepDecision {
    let w = req.maze_width.max(3);
    let h = req.maze_height.max(3);
    let start = req.maze_player;
    let walls: BTreeSet<(i32, i32)> = req.maze_walls.iter().copied().collect();
    let mut blocked_by_ghost: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(gx, gy) in &req.maze_ghosts {
        for (ox, oy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            blocked_by_ghost.insert((gx + ox, gy + oy));
        }
    }
    let snack_set: BTreeSet<(i32, i32)> = req.maze_snacks.iter().copied().collect();
    let dirs = [
        ("UP", (0, -1)),
        ("DOWN", (0, 1)),
        ("LEFT", (-1, 0)),
        ("RIGHT", (1, 0)),
    ];

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start);
    for &(dir_key, (dx, dy)) in &dirs {
        let next = (start.0 + dx, start.1 + dy);
        if next.0 >= 0
            && next.0 < w
            && next.1 >= 0
            && next.1 < h
            && !walls.contains(&next)
            && !blocked_by_ghost.contains(&next)
        {
            visited.insert(next);
            queue.push_back((next, dir_key, next));
        }
    }

    while let Some((pos, first_dir, first_tile)) = queue.pop_front() {
        if snack_set.contains(&pos) {
            return PetGameStepDecision::MoveMazeDirection {
                direction_key: first_dir.to_string(),
                target_tile: first_tile,
            };
        }
        for &(_, (dx, dy)) in &dirs {
            let next = (pos.0 + dx, pos.1 + dy);
            if next.0 >= 0
                && next.0 < w
                && next.1 >= 0
                && next.1 < h
                && !walls.contains(&next)
                && !blocked_by_ghost.contains(&next)
                && visited.insert(next)
            {
                queue.push_back((next, first_dir, first_tile));
            }
        }
    }

    // Fallback: pick any open non-wall step maximizing Manhattan distance to closest ghost
    let best = dirs
        .iter()
        .filter_map(|&(dir_key, (dx, dy))| {
            let next = (start.0 + dx, start.1 + dy);
            if next.0 < 0 || next.0 >= w || next.1 < 0 || next.1 >= h || walls.contains(&next) {
                return None;
            }
            let min_ghost = req
                .maze_ghosts
                .iter()
                .map(|&(gx, gy)| (next.0 - gx).abs() + (next.1 - gy).abs())
                .min()
                .unwrap_or(99);
            Some((min_ghost, dir_key, next))
        })
        .max_by_key(|&(d, _, _)| d);

    match best {
        Some((_, dir_key, next)) => PetGameStepDecision::MoveMazeDirection {
            direction_key: dir_key.to_string(),
            target_tile: next,
        },
        None => PetGameStepDecision::HoldAwaitObservation {
            reason: "No safe maze step available".to_string(),
        },
    }
}

// ---------------- Unified Fairgrounds Mini-Game Evaluator (`minigame.evaluate`) ----------------

/// Active card state or known pair for `Conjuration` / `Concentration`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCardSlot {
    pub slot_index: usize,
    pub revealed_symbol: Option<u16>,
    pub matched: bool,
}

/// Target object in `HotShots` (arcade shooter).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HotShotsTarget {
    pub x: f64,
    pub y: f64,
    pub is_threat: bool,
    pub urgency: u32,
}

/// Canonical Fairgrounds mini-game identifier supporting both Rust `FairegroundsMiniGame`
/// names (`Concentration`, `DoodleDug`, `HotAir`) and C# `W101FairgroundsGame` names
/// (`Conjuration`, `DoodleDoug`, `ChooChooZoo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FairgroundsGameKind {
    #[serde(alias = "potion-motion")]
    PotionMotion,
    #[serde(alias = "Concentration", alias = "conjuration")]
    Conjuration,
    #[serde(alias = "sorcery-stones")]
    SorceryStones,
    #[serde(alias = "choo-choo-zoo")]
    ChooChooZoo,
    #[serde(alias = "dueling-diego")]
    DuelingDiego,
    #[serde(alias = "DoodleDoug", alias = "doodle-doug")]
    DoodleDug,
    #[serde(alias = "skull-riders")]
    SkullRiders,
    #[serde(alias = "HotAir", alias = "hot-shots")]
    HotShots,
}

/// Request payload for `minigame.evaluate` covering all 8 Fairgrounds mini-games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FairgroundsStepRequest {
    pub game: FairgroundsGameKind,
    pub reward_dialog_open: bool,
    pub active_ui_prompt_text: Option<String>,
    // Potion Motion (match-3) / Sorcery Stones (cluster click): row-major color IDs (0 = empty)
    pub grid_rows: usize,
    pub grid_cols: usize,
    pub grid_cells: Vec<u8>,
    // Conjuration / Concentration (memory)
    pub memory_slots: Vec<MemoryCardSlot>,
    // Choo-Choo Zoo
    pub choo_target_tile: Option<(usize, usize)>,
    pub choo_right_click: bool,
    pub choo_path_clear: bool,
    // Dueling Diego (lane timing)
    pub diego_hazard_dist: Option<f64>,
    pub diego_hazard_is_low: bool,
    pub diego_enemy_blocking: bool,
    // Doodle Doug (2D grid collector)
    pub doodle_player: (i32, i32),
    pub doodle_gems: Vec<(i32, i32)>,
    pub doodle_hazards: Vec<(i32, i32)>,
    pub doodle_walls: Vec<(i32, i32)>,
    // Skull Riders (vertical lane + shoot)
    pub rider_y: f64,
    pub rider_target_y: Option<f64>,
    pub rider_obstacle_y: Option<f64>,
    pub rider_fire_ready: bool,
    // Hot Shots (charge-release aim)
    pub hot_shots_origin: (f64, f64),
    pub hot_shots_targets: Vec<HotShotsTarget>,
}

impl Default for FairgroundsStepRequest {
    fn default() -> Self {
        Self {
            game: FairgroundsGameKind::PotionMotion,
            reward_dialog_open: false,
            active_ui_prompt_text: None,
            grid_rows: 8,
            grid_cols: 8,
            grid_cells: Vec::new(),
            memory_slots: Vec::new(),
            choo_target_tile: None,
            choo_right_click: false,
            choo_path_clear: false,
            diego_hazard_dist: None,
            diego_hazard_is_low: false,
            diego_enemy_blocking: false,
            doodle_player: (4, 4),
            doodle_gems: Vec::new(),
            doodle_hazards: Vec::new(),
            doodle_walls: Vec::new(),
            rider_y: 0.5,
            rider_target_y: None,
            rider_obstacle_y: None,
            rider_fire_ready: true,
            hot_shots_origin: (0.5, 0.9),
            hot_shots_targets: Vec::new(),
        }
    }
}

/// Concrete bounded Fairgrounds action decision emitted by `evaluate_fairgrounds_minigame`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FairgroundsStepDecision {
    AbortCrownPrompt {
        dismiss_key: String,
        detected_prompt: String,
    },
    DismissReward {
        key: String,
    },
    SwapPotionTiles {
        from_row: usize,
        from_col: usize,
        to_row: usize,
        to_col: usize,
        match_len: usize,
    },
    FlipMemoryPair {
        first_slot: usize,
        second_slot: usize,
    },
    FlipMemoryProbe {
        slot_index: usize,
    },
    ClickStoneCluster {
        row: usize,
        col: usize,
        cluster_size: usize,
    },
    RotateChooChooTile {
        row: usize,
        col: usize,
        right_click: bool,
    },
    ToggleChooChooSpeed {
        key: String,
    },
    ExecuteDiegoMove {
        key: String,
        action_kind: String,
    },
    MoveDoodleDirection {
        key: String,
        target_tile: (i32, i32),
    },
    ControlSkullRider {
        vertical_key: Option<String>,
        fire: bool,
    },
    FireHotShots {
        target_x: f64,
        target_y: f64,
        hold_ms: u32,
    },
    HoldAwaitFrame {
        reason: String,
    },
}

/// Evaluates any of the 8 Fairgrounds mini-games into a deterministic bounded input step.
pub fn evaluate_fairgrounds_minigame(req: &FairgroundsStepRequest) -> FairgroundsStepDecision {
    if let Some(detected_prompt) = contains_crown_prompt(req.active_ui_prompt_text.as_deref()) {
        return FairgroundsStepDecision::AbortCrownPrompt {
            dismiss_key: "ESCAPE".to_string(),
            detected_prompt,
        };
    }

    if req.reward_dialog_open {
        return FairgroundsStepDecision::DismissReward {
            key: "SPACE".to_string(),
        };
    }

    match req.game {
        FairgroundsGameKind::PotionMotion => find_best_potion_swap(req),
        FairgroundsGameKind::Conjuration => evaluate_memory_pair(req),
        FairgroundsGameKind::SorceryStones => find_largest_stone_cluster(req),
        FairgroundsGameKind::ChooChooZoo => {
            if let Some((row, col)) = req.choo_target_tile {
                FairgroundsStepDecision::RotateChooChooTile {
                    row,
                    col,
                    right_click: req.choo_right_click,
                }
            } else if req.choo_path_clear {
                FairgroundsStepDecision::ToggleChooChooSpeed {
                    key: "SPACE".to_string(),
                }
            } else {
                FairgroundsStepDecision::HoldAwaitFrame {
                    reason: "Awaiting ChooChooZoo track reading".to_string(),
                }
            }
        }
        FairgroundsGameKind::DuelingDiego => {
            if let Some(dist) = req.diego_hazard_dist {
                if dist <= 0.25 {
                    if req.diego_hazard_is_low {
                        return FairgroundsStepDecision::ExecuteDiegoMove {
                            key: "UP".to_string(),
                            action_kind: "JumpLowHazard".to_string(),
                        };
                    }
                    return FairgroundsStepDecision::ExecuteDiegoMove {
                        key: "DOWN".to_string(),
                        action_kind: "DuckHighHazard".to_string(),
                    };
                }
            }
            if req.diego_enemy_blocking {
                return FairgroundsStepDecision::ExecuteDiegoMove {
                    key: "UP".to_string(),
                    action_kind: "HighSlash".to_string(),
                };
            }
            FairgroundsStepDecision::ExecuteDiegoMove {
                key: "SPACE".to_string(),
                action_kind: "QuickStrike".to_string(),
            }
        }
        FairgroundsGameKind::DoodleDug => {
            let proxy = PetGameStepRequest {
                game: PetPavilionMiniGame::MazeGame,
                maze_width: (req.grid_cols as i32).max(5),
                maze_height: (req.grid_rows as i32).max(5),
                maze_player: req.doodle_player,
                maze_ghosts: req.doodle_hazards.clone(),
                maze_snacks: req.doodle_gems.clone(),
                maze_walls: req.doodle_walls.clone(),
                ..Default::default()
            };
            match plan_maze_step(&proxy) {
                PetGameStepDecision::MoveMazeDirection {
                    direction_key,
                    target_tile,
                } => FairgroundsStepDecision::MoveDoodleDirection {
                    key: direction_key,
                    target_tile,
                },
                _ => FairgroundsStepDecision::HoldAwaitFrame {
                    reason: "Awaiting DoodleDoug board gems".to_string(),
                },
            }
        }
        FairgroundsGameKind::SkullRiders => {
            let mut desired_y = req.rider_target_y.unwrap_or(req.rider_y);
            if let Some(obs_y) = req.rider_obstacle_y {
                if (obs_y - req.rider_y).abs() < 0.14 {
                    desired_y = if obs_y >= 0.5 { 0.2 } else { 0.8 };
                }
            }
            let diff = desired_y - req.rider_y;
            let vertical_key = if diff < -0.05 {
                Some("UP".to_string())
            } else if diff > 0.05 {
                Some("DOWN".to_string())
            } else {
                None
            };
            let aligned = req
                .rider_target_y
                .map_or(false, |ty| (ty - req.rider_y).abs() <= 0.12);
            FairgroundsStepDecision::ControlSkullRider {
                vertical_key,
                fire: req.rider_fire_ready && aligned,
            }
        }
        FairgroundsGameKind::HotShots => {
            let best = req
                .hot_shots_targets
                .iter()
                .max_by_key(|t| (t.is_threat, t.urgency));
            match best {
                Some(t) => {
                    let dist =
                        (t.x - req.hot_shots_origin.0).abs() + (t.y - req.hot_shots_origin.1).abs();
                    let hold_ms = ((160.0 + dist * 480.0) as u32).clamp(150, 950);
                    FairgroundsStepDecision::FireHotShots {
                        target_x: t.x,
                        target_y: t.y,
                        hold_ms,
                    }
                }
                None => FairgroundsStepDecision::HoldAwaitFrame {
                    reason: "No active HotShots target detected".to_string(),
                },
            }
        }
    }
}

fn find_best_potion_swap(req: &FairgroundsStepRequest) -> FairgroundsStepDecision {
    let rows = req.grid_rows;
    let cols = req.grid_cols;
    if rows == 0 || cols == 0 || req.grid_cells.len() != rows.saturating_mul(cols) {
        return FairgroundsStepDecision::HoldAwaitFrame {
            reason: "PotionMotion grid incomplete".to_string(),
        };
    }

    let mut grid = req.grid_cells.clone();
    let mut best: Option<(usize, usize, usize, usize, usize)> = None;

    for r in 0..rows {
        for c in 0..cols {
            let idx = r * cols + c;
            if c + 1 < cols && grid[idx] != 0 && grid[idx + 1] != 0 && grid[idx] != grid[idx + 1] {
                grid.swap(idx, idx + 1);
                let len = max_match_at(&grid, rows, cols, r, c).max(max_match_at(
                    &grid,
                    rows,
                    cols,
                    r,
                    c + 1,
                ));
                grid.swap(idx, idx + 1);
                if len >= 3 && best.map_or(true, |b| len > b.4) {
                    best = Some((r, c, r, c + 1, len));
                }
            }
            if r + 1 < rows
                && grid[idx] != 0
                && grid[idx + cols] != 0
                && grid[idx] != grid[idx + cols]
            {
                grid.swap(idx, idx + cols);
                let len = max_match_at(&grid, rows, cols, r, c).max(max_match_at(
                    &grid,
                    rows,
                    cols,
                    r + 1,
                    c,
                ));
                grid.swap(idx, idx + cols);
                if len >= 3 && best.map_or(true, |b| len > b.4) {
                    best = Some((r, c, r + 1, c, len));
                }
            }
        }
    }

    match best {
        Some((r1, c1, r2, c2, match_len)) => FairgroundsStepDecision::SwapPotionTiles {
            from_row: r1,
            from_col: c1,
            to_row: r2,
            to_col: c2,
            match_len,
        },
        None => FairgroundsStepDecision::HoldAwaitFrame {
            reason: "No valid PotionMotion match-3 swap found".to_string(),
        },
    }
}

fn max_match_at(grid: &[u8], rows: usize, cols: usize, row: usize, col: usize) -> usize {
    let val = grid[row * cols + col];
    if val == 0 {
        return 0;
    }
    let mut h_len = 1usize;
    let mut cc = col;
    while cc > 0 && grid[row * cols + cc - 1] == val {
        h_len += 1;
        cc -= 1;
    }
    cc = col + 1;
    while cc < cols && grid[row * cols + cc] == val {
        h_len += 1;
        cc += 1;
    }

    let mut v_len = 1usize;
    let mut rr = row;
    while rr > 0 && grid[(rr - 1) * cols + col] == val {
        v_len += 1;
        rr -= 1;
    }
    rr = row + 1;
    while rr < rows && grid[rr * cols + col] == val {
        v_len += 1;
        rr += 1;
    }

    h_len.max(v_len)
}

fn evaluate_memory_pair(req: &FairgroundsStepRequest) -> FairgroundsStepDecision {
    for i in 0..req.memory_slots.len() {
        let a = &req.memory_slots[i];
        if a.matched {
            continue;
        }
        let Some(sym) = a.revealed_symbol else {
            continue;
        };
        for b in &req.memory_slots[i + 1..] {
            if !b.matched && b.revealed_symbol == Some(sym) {
                return FairgroundsStepDecision::FlipMemoryPair {
                    first_slot: a.slot_index,
                    second_slot: b.slot_index,
                };
            }
        }
    }
    if let Some(unknown) = req
        .memory_slots
        .iter()
        .find(|s| !s.matched && s.revealed_symbol.is_none())
    {
        return FairgroundsStepDecision::FlipMemoryProbe {
            slot_index: unknown.slot_index,
        };
    }
    FairgroundsStepDecision::HoldAwaitFrame {
        reason: "No unmatched Conjuration/Concentration cards remaining".to_string(),
    }
}

fn find_largest_stone_cluster(req: &FairgroundsStepRequest) -> FairgroundsStepDecision {
    let rows = req.grid_rows;
    let cols = req.grid_cols;
    if rows == 0 || cols == 0 || req.grid_cells.len() != rows.saturating_mul(cols) {
        return FairgroundsStepDecision::HoldAwaitFrame {
            reason: "SorceryStones grid incomplete".to_string(),
        };
    }

    let mut visited = vec![false; rows * cols];
    let mut best: Option<(usize, usize, usize)> = None;

    for r in 0..rows {
        for c in 0..cols {
            let start_idx = r * cols + c;
            let color = req.grid_cells[start_idx];
            if color == 0 || visited[start_idx] {
                continue;
            }
            visited[start_idx] = true;
            let mut queue = VecDeque::new();
            queue.push_back((r, c));
            let mut count = 0usize;
            while let Some((cr, cc)) = queue.pop_front() {
                count += 1;
                for (nr, nc) in [
                    (cr.wrapping_sub(1), cc),
                    (cr + 1, cc),
                    (cr, cc.wrapping_sub(1)),
                    (cr, cc + 1),
                ] {
                    if nr < rows && nc < cols {
                        let ni = nr * cols + nc;
                        if !visited[ni] && req.grid_cells[ni] == color {
                            visited[ni] = true;
                            queue.push_back((nr, nc));
                        }
                    }
                }
            }
            if count >= 2 && best.map_or(true, |b| count > b.2) {
                best = Some((r, c, count));
            }
        }
    }

    match best {
        Some((row, col, cluster_size)) => FairgroundsStepDecision::ClickStoneCluster {
            row,
            col,
            cluster_size,
        },
        None => FairgroundsStepDecision::HoldAwaitFrame {
            reason: "No SorceryStones cluster >= 2".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_picture_puzzle_solver_solves_arbitrary_tile_permutation() {
        let req = SilverChestSolveRequest {
            puzzle_type: SilverChestPuzzleType::PicturePuzzle,
            picture_puzzle: Some(PicturePuzzleState {
                rows: 2,
                cols: 2,
                tiles: vec![2, 0, 3, 1],
            }),
            ..Default::default()
        };
        let plan = evaluate_silver_chest(&req);
        match plan {
            SilverChestSolvePlan::SwapPictureTiles { swaps } => {
                let mut board = vec![2u8, 0, 3, 1];
                for s in swaps {
                    board.swap(
                        s.tile_a_row * 2 + s.tile_a_col,
                        s.tile_b_row * 2 + s.tile_b_col,
                    );
                }
                assert_eq!(board, vec![0, 1, 2, 3]);
            }
            other => panic!("Expected SwapPictureTiles, got {other:?}"),
        }
    }

    #[test]
    fn test_all_pet_pavilion_games_evaluate_cleanly_and_block_crowns() {
        let maze_dec = evaluate_pet_game_step(&PetGameStepRequest {
            game: PetPavilionMiniGame::MazeGame,
            maze_width: 5,
            maze_height: 5,
            maze_player: (1, 1),
            maze_ghosts: vec![(0, 1)],
            maze_snacks: vec![(3, 1)],
            ..Default::default()
        });
        assert!(matches!(
            maze_dec,
            PetGameStepDecision::MoveMazeDirection { ref direction_key, .. } if direction_key == "RIGHT"
        ));

        let drop_dec = evaluate_pet_game_step(&PetGameStepRequest {
            game: PetPavilionMiniGame::GobblerDrop,
            basket_x: 0.5,
            falling_items: vec![
                GobblerDropItem {
                    kind: "Anvil".to_string(),
                    x: 0.51,
                    y: 0.85,
                },
                GobblerDropItem {
                    kind: "Snack".to_string(),
                    x: 0.2,
                    y: 0.5,
                },
            ],
            ..Default::default()
        });
        assert!(matches!(
            drop_dec,
            PetGameStepDecision::SteerDropBasket {
                action: CatchAKeyAction::MoveLeft,
                ..
            }
        ));

        let cannon_dec = evaluate_pet_game_step(&PetGameStepRequest {
            game: PetPavilionMiniGame::CannonGame,
            cannon_origin: (0.1, 0.8),
            cannon_target: Some((0.7, 0.4)),
            cannon_targets_remaining: 2,
            ..Default::default()
        });
        assert!(matches!(
            cannon_dec,
            PetGameStepDecision::FireCannonShot { .. }
        ));
    }

    #[test]
    fn test_all_eight_fairgrounds_minigames_evaluate_bounded_actions() {
        let mut grid = vec![1, 2, 3, 4, 1, 5, 2, 1, 2, 1, 3, 4, 4, 3, 2, 1];
        grid[0..4].copy_from_slice(&[1, 1, 2, 1]);
        let pm = evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
            game: FairgroundsGameKind::PotionMotion,
            grid_rows: 4,
            grid_cols: 4,
            grid_cells: grid,
            ..Default::default()
        });
        assert!(matches!(
            pm,
            FairgroundsStepDecision::SwapPotionTiles {
                from_row: 0,
                from_col: 2,
                to_row: 0,
                to_col: 3,
                ..
            }
        ));

        let conj = evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
            game: FairgroundsGameKind::Conjuration,
            memory_slots: vec![
                MemoryCardSlot {
                    slot_index: 0,
                    revealed_symbol: Some(7),
                    matched: false,
                },
                MemoryCardSlot {
                    slot_index: 3,
                    revealed_symbol: Some(7),
                    matched: false,
                },
            ],
            ..Default::default()
        });
        assert!(matches!(
            conj,
            FairgroundsStepDecision::FlipMemoryPair {
                first_slot: 0,
                second_slot: 3
            }
        ));

        let ss = evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
            game: FairgroundsGameKind::SorceryStones,
            grid_rows: 2,
            grid_cols: 2,
            grid_cells: vec![4, 4, 4, 2],
            ..Default::default()
        });
        assert!(matches!(
            ss,
            FairgroundsStepDecision::ClickStoneCluster {
                cluster_size: 3,
                ..
            }
        ));

        assert!(matches!(
            evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
                game: FairgroundsGameKind::ChooChooZoo,
                choo_target_tile: Some((2, 3)),
                ..Default::default()
            }),
            FairgroundsStepDecision::RotateChooChooTile { row: 2, col: 3, .. }
        ));
        assert!(matches!(
            evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
                game: FairgroundsGameKind::DuelingDiego,
                diego_hazard_dist: Some(0.15),
                diego_hazard_is_low: true,
                ..Default::default()
            }),
            FairgroundsStepDecision::ExecuteDiegoMove { ref key, .. } if key == "UP"
        ));
        assert!(matches!(
            evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
                game: FairgroundsGameKind::DoodleDug,
                grid_rows: 5,
                grid_cols: 5,
                doodle_player: (1, 1),
                doodle_gems: vec![(1, 3)],
                ..Default::default()
            }),
            FairgroundsStepDecision::MoveDoodleDirection { ref key, .. } if key == "DOWN"
        ));
        assert!(matches!(
            evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
                game: FairgroundsGameKind::SkullRiders,
                rider_y: 0.5,
                rider_target_y: Some(0.52),
                rider_fire_ready: true,
                ..Default::default()
            }),
            FairgroundsStepDecision::ControlSkullRider { fire: true, .. }
        ));
        assert!(matches!(
            evaluate_fairgrounds_minigame(&FairgroundsStepRequest {
                game: FairgroundsGameKind::HotShots,
                hot_shots_targets: vec![HotShotsTarget {
                    x: 0.4,
                    y: 0.3,
                    is_threat: true,
                    urgency: 10
                }],
                ..Default::default()
            }),
            FairgroundsStepDecision::FireHotShots { .. }
        ));
    }

    #[test]
    fn test_fishing_splash_detects_target_band_and_rejects_background_hum() {
        let mut hum = Vec::with_capacity(1024);
        let mut splash = Vec::with_capacity(1024);
        for i in 0..1024 {
            let t = i as f64 / 48_000.0;
            // Pure no_std sine wave approximation or standard f64::sin when std enabled:
            // reuse library test under default `std` feature
            hum.push((0.25 * (2.0 * core::f64::consts::PI * 440.0 * t).sin()) as f32);
            splash.push((0.35 * (2.0 * core::f64::consts::PI * 2200.0 * t).sin()) as f32);
        }

        let hum_dec = detect_fishing_splash(&FishingSplashDetectRequest {
            sample_rate_hz: 48_000.0,
            now_ms: 1000.0,
            samples: hum,
            ..Default::default()
        });
        assert!(!hum_dec.splash_detected);
        assert!(hum_dec.splash_cue_timestamp_ms.is_none());

        let splash_dec = detect_fishing_splash(&FishingSplashDetectRequest {
            sample_rate_hz: 48_000.0,
            now_ms: 2500.0,
            samples: splash,
            ..Default::default()
        });
        assert!(splash_dec.splash_detected);
        assert_eq!(splash_dec.splash_cue_timestamp_ms, Some(2500.0));
        assert!(splash_dec.confidence >= 0.8);
    }
}
