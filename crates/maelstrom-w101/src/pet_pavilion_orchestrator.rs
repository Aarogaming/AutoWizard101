//! `pet_pavilion_orchestrator`: End-to-end Pet Pavilion mini-game training & snack feeding orchestrator.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Closed-Loop Pet Training:
//!    Coordinates the complete Wizard101 Pet Pavilion training cycle:
//!    - Kiosk interaction and mini-game selection (`DanceGame`, `GobblerDrop`, `MazeGame`).
//!    - Directional arrow sequence playback (`Up`, `Down`, `Left`, `Right`) for the Dance Game.
//!    - Zero-waste exit evaluation (halting at 3 rounds for Pet Promenade or 5 rounds for 4 Max XP cap).
//!    - Authorized post-game snack feeding optimization (matching pet school and class affinity bonuses).
//! 2. Snack Feeding Safety Policy Gate:
//!    Per `AGENTS.md`: "Snack feeding and client restart are permitted in an authorized live session
//!    with an exact policy and verified post-condition; they remain prohibited in unattended background work."
//!    Snack feeding is guarded by `SnackFeedingPolicy.authorized` (default: `false`). Unattended sessions
//!    never consume player snacks without explicit authorization.
//! 3. Supervisory Interlocks:
//!    Monitors `DispatchSupervisor`. If the supervisor enters a paused state (loading screen, window blur,
//!    human mouse activity), any pending arrow key presses and mouse clicks are immediately released.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.pets.pavilion-training",
        inputs: &["pet-state", "observations"],
        outputs: &["input-events"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Actions,
            maelstrom_core::data_service::DataTopic::Resources,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use crate::combat_turn_evaluator::MagicSchool;
use crate::minigame_domain::{
    evaluate_dance_game_exit, PetAgeBracket, PetGameExitDecision, PetGameGoal, PetPavilionMiniGame,
};

/// Directional arrow key used in Pet Dance Game sequences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DanceArrow {
    Up,
    Down,
    Left,
    Right,
}

impl DanceArrow {
    /// Returns the virtual key code for this direction arrow.
    pub const fn key_code(&self) -> u32 {
        match self {
            DanceArrow::Left => 0x25,  // VK_LEFT
            DanceArrow::Up => 0x26,    // VK_UP
            DanceArrow::Right => 0x27, // VK_RIGHT
            DanceArrow::Down => 0x28,  // VK_DOWN
        }
    }
}

/// The 5 core pet training stats in Wizard101.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PetStatType {
    Strength,
    Intellect,
    Agility,
    Will,
    Power,
}

/// Affinity classification of a pet snack for a specific pet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnackAffinity {
    /// Matches both pet school and favorite snack class: +2 bonus XP.
    Loved,
    /// Matches pet school OR favorite snack class: +1 bonus XP.
    Liked,
    /// Neither matches: +0 bonus XP.
    Indifferent,
}

impl SnackAffinity {
    /// Bonus XP awarded for this affinity level.
    pub const fn bonus_xp(&self) -> u32 {
        match self {
            SnackAffinity::Loved => 2,
            SnackAffinity::Liked => 1,
            SnackAffinity::Indifferent => 0,
        }
    }
}

/// A pet snack item usable for post-game pet training.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetSnack {
    pub id: u32,
    pub name: String,
    pub rank: u8,
    pub school: MagicSchool,
    pub snack_class: String,
    pub base_xp: u32,
    pub stat_boosts: Vec<(PetStatType, u32)>,
    pub quantity: u32,
}

impl PetSnack {
    pub fn new(
        id: u32,
        name: impl Into<String>,
        rank: u8,
        school: MagicSchool,
        snack_class: impl Into<String>,
        base_xp: u32,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            rank,
            school,
            snack_class: snack_class.into(),
            base_xp,
            stat_boosts: Vec::new(),
            quantity: 1,
        }
    }
}

/// Dance arrow keybinding entry for externalized `pet_and_chest_catalog.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DanceArrowBinding {
    pub arrow: DanceArrow,
    pub vk_code: u32,
}

/// Snack affinity XP bonus entry for externalized `pet_and_chest_catalog.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnackAffinityBonus {
    pub affinity: SnackAffinity,
    pub bonus_xp: u32,
}

/// Externalizable W101 Pet Pavilion & Silver Chest policy catalog (`games/w101/pet_and_chest_catalog.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetAndChestCatalogPack {
    pub schema_version: u32,
    pub workspace_id: String,
    pub dance_arrows: Vec<DanceArrowBinding>,
    pub affinity_bonuses: Vec<SnackAffinityBonus>,
    pub silver_chest_policy: crate::minigame_domain::SilverChestPackPolicy,
    /// Where each field comes from (see `crate::catalog_provenance`).
    #[serde(default)]
    pub provenance: crate::catalog_provenance::CatalogProvenance,
}

impl PetAndChestCatalogPack {
    /// Builds the canonical W101 Pet Pavilion & Silver Chest catalog from static defaults.
    pub fn w101_default() -> Self {
        Self {
            schema_version: 1,
            workspace_id: String::from("w101"),
            dance_arrows: vec![
                DanceArrowBinding {
                    arrow: DanceArrow::Up,
                    vk_code: DanceArrow::Up.key_code(),
                },
                DanceArrowBinding {
                    arrow: DanceArrow::Down,
                    vk_code: DanceArrow::Down.key_code(),
                },
                DanceArrowBinding {
                    arrow: DanceArrow::Left,
                    vk_code: DanceArrow::Left.key_code(),
                },
                DanceArrowBinding {
                    arrow: DanceArrow::Right,
                    vk_code: DanceArrow::Right.key_code(),
                },
            ],
            affinity_bonuses: vec![
                SnackAffinityBonus {
                    affinity: SnackAffinity::Loved,
                    bonus_xp: SnackAffinity::Loved.bonus_xp(),
                },
                SnackAffinityBonus {
                    affinity: SnackAffinity::Liked,
                    bonus_xp: SnackAffinity::Liked.bonus_xp(),
                },
                SnackAffinityBonus {
                    affinity: SnackAffinity::Indifferent,
                    bonus_xp: SnackAffinity::Indifferent.bonus_xp(),
                },
            ],
            silver_chest_policy: (&crate::minigame_domain::SilverChestPolicy::default()).into(),
            provenance: crate::catalog_provenance::CatalogProvenance::unverified()
                .source(
                    "win32-virtual-keys",
                    "Windows virtual-key codes for the arrow keys (VK_LEFT..VK_DOWN, 0x25-0x28);                      that the dance game reads the arrow keys is an assumption",
                )
                .field("dance_arrows", "win32-virtual-keys")
                .field("affinity_bonuses", crate::catalog_provenance::UNSOURCED)
                .field("silver_chest_policy", crate::catalog_provenance::MAELSTROM_POLICY),
        }
    }
}

impl PetSnack {
    pub fn with_boost(mut self, stat: PetStatType, amount: u32) -> Self {
        self.stat_boosts.push((stat, amount));
        self
    }

    pub fn with_quantity(mut self, quantity: u32) -> Self {
        self.quantity = quantity;
        self
    }

    /// Evaluates affinity against a pet's school and favorite snack class.
    pub fn evaluate_affinity(
        &self,
        pet_school: MagicSchool,
        favorite_class: &str,
    ) -> SnackAffinity {
        let school_match = self.school == pet_school;
        let class_match = self.snack_class.eq_ignore_ascii_case(favorite_class);

        if school_match && class_match {
            SnackAffinity::Loved
        } else if school_match || class_match {
            SnackAffinity::Liked
        } else {
            SnackAffinity::Indifferent
        }
    }

    /// Total XP gained including affinity bonus.
    pub fn total_xp(&self, pet_school: MagicSchool, favorite_class: &str) -> u32 {
        self.base_xp
            + self
                .evaluate_affinity(pet_school, favorite_class)
                .bonus_xp()
    }
}

/// Policy governing authorized post-game snack feeding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnackFeedingPolicy {
    /// Strict authorization gate. Invariant: Default is false.
    /// Snack feeding will NOT execute unless explicitly authorized by the caller/user.
    pub authorized: bool,
    /// Maximum snack rank permitted to feed (e.g. Rank 1..7 to protect Rank 8/9 mega snacks).
    pub max_snack_rank: u8,
    /// Whether Rank 8 and 9 mega snacks (base XP >= 25) are permitted to be consumed.
    pub allow_mega_snacks: bool,
    /// Minimum snack inventory count to keep as a reserve buffer per snack type.
    pub reserve_count: u32,
    /// Optional priority stat to boost (Strength, Intellect, Agility, Will, Power).
    pub prioritize_stat: Option<PetStatType>,
}

impl Default for SnackFeedingPolicy {
    fn default() -> Self {
        Self {
            authorized: false,
            max_snack_rank: 7,
            allow_mega_snacks: false,
            reserve_count: 1,
            prioritize_stat: None,
        }
    }
}

/// Operational phase within a pet training session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PetTrainingPhase {
    /// Inactive / standing by in the Pet Pavilion.
    Inactive,
    /// Approaching the game kiosk and opening mini-game menu ('X').
    EnteringKiosk,
    /// Selecting the chosen mini-game (e.g. Dance Game).
    SelectingGame,
    /// Actively playing the Dance Game, transmitting arrow sequence.
    PlayingDanceGame { round: u32, sequence_index: usize },
    /// Evaluating zero-waste exit rules after round completion.
    EvaluatingZeroWasteExit,
    /// Zero-waste exit threshold reached; exiting game to save time.
    ZeroWasteExit,
    /// Waiting for the post-game summary / snack feeding prompt to appear.
    AwaitingSnackScreen,
    /// Evaluating and selecting the optimal authorized snack.
    FeedingSnack,
    /// Clicking snack slot and feeding pet.
    SnackFeedActuation,
    /// Training session concluded; XP awarded and ready for next run.
    RunCompleted,
    /// Energy depleted below required kiosk entry cost.
    EnergyExhausted,
    /// Supervisory paused due to loading, focus loss, or user mouse takeover.
    Paused,
}

/// Telemetry receipt produced on each pet training orchestration cycle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetTrainingStepReceipt {
    pub timestamp_ms: f64,
    pub phase: PetTrainingPhase,
    pub energy_spent: u32,
    pub rounds_won: u32,
    pub game_xp_awarded: u32,
    pub snack_fed: Option<String>,
    pub snack_xp_awarded: u32,
    pub total_xp_awarded: u32,
    pub zero_waste_exit_triggered: bool,
    pub action_submitted: bool,
}

/// Configuration settings for the Pet Pavilion orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetPavilionConfig {
    /// Mini-game selected for training (default: DanceGame).
    pub mini_game: PetPavilionMiniGame,
    /// Training goal (default: MaxPetXp).
    pub goal: PetGameGoal,
    /// Pet age bracket for energy cost calculation.
    pub pet_age: PetAgeBracket,
    /// Magic school of the equipped pet.
    pub pet_school: MagicSchool,
    /// Favorite snack category/class of the equipped pet (e.g. "Fruit", "Dessert", "Meal").
    pub favorite_snack_class: String,
    /// Snack feeding policy (authorizations, rank limits, mega snack protection).
    pub snack_policy: SnackFeedingPolicy,
    /// Inter-arrow delay in milliseconds during Dance Game playback (default: 400.0).
    pub arrow_playback_interval_ms: f64,
    /// Kiosk interaction key code (default: 0x58 = 'X').
    pub interact_key_code: u32,
    /// Normalized screen point (0..800, 0..600 canvas) for Dance Game selection button.
    pub game_select_button: (i32, i32),
    /// Normalized screen point for the "Feed Pet" button on the summary screen.
    pub feed_button: (i32, i32),
    /// Normalized screen point for the "Skip Snack / Exit" button.
    pub skip_snack_button: (i32, i32),
}

impl Default for PetPavilionConfig {
    fn default() -> Self {
        Self {
            mini_game: PetPavilionMiniGame::DanceGame,
            goal: PetGameGoal::MaxPetXp,
            pet_age: PetAgeBracket::Baby,
            pet_school: MagicSchool::Fire,
            favorite_snack_class: "Fruit".to_string(),
            snack_policy: SnackFeedingPolicy::default(),
            arrow_playback_interval_ms: 400.0,
            interact_key_code: 0x58,
            game_select_button: (400, 480),
            feed_button: (480, 480),
            skip_snack_button: (320, 480),
        }
    }
}

/// Output product of a pet training orchestration cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct PetTrainingOrchestratorStep {
    pub phase: PetTrainingPhase,
    pub events: Vec<InputEvent>,
    pub rounds_won: u32,
    pub game_xp: u32,
    pub snack_fed: Option<String>,
    pub snack_xp: u32,
    pub action_submitted: bool,
}

/// Autonomous Pet Pavilion training & snack feeding orchestrator.
#[derive(Debug)]
pub struct PetPavilionOrchestrator {
    config: PetPavilionConfig,
    phase: PetTrainingPhase,
    phase_entered_at_ms: f64,
    last_action_time_ms: f64,
    current_rounds_won: u32,
    active_arrow_sequence: Vec<DanceArrow>,
    current_arrow_index: usize,
    snack_inventory: Vec<PetSnack>,
    selected_snack: Option<PetSnack>,
    game_xp_awarded: u32,
    snack_xp_awarded: u32,
    total_runs_completed: u32,
    receipts: Vec<PetTrainingStepReceipt>,
}

impl PetPavilionOrchestrator {
    /// Creates a new `PetPavilionOrchestrator`.
    pub fn new(config: PetPavilionConfig, snacks: Vec<PetSnack>) -> Self {
        Self {
            config,
            phase: PetTrainingPhase::Inactive,
            phase_entered_at_ms: 0.0,
            last_action_time_ms: 0.0,
            current_rounds_won: 0,
            active_arrow_sequence: Vec::new(),
            current_arrow_index: 0,
            snack_inventory: snacks,
            selected_snack: None,
            game_xp_awarded: 0,
            snack_xp_awarded: 0,
            total_runs_completed: 0,
            receipts: Vec::new(),
        }
    }

    /// Initiates a training run at the Pet Pavilion kiosk.
    pub fn start_training(&mut self, current_energy: u32, now_ms: f64) {
        let entry_cost = self.config.pet_age.energy_cost();
        if current_energy < entry_cost {
            self.transition_to(PetTrainingPhase::EnergyExhausted, now_ms);
        } else {
            self.current_rounds_won = 0;
            self.current_arrow_index = 0;
            self.active_arrow_sequence.clear();
            self.selected_snack = None;
            self.game_xp_awarded = 0;
            self.snack_xp_awarded = 0;
            self.transition_to(PetTrainingPhase::EnteringKiosk, now_ms);
        }
    }

    /// Stops or cancels training, resetting active sequences and state.
    pub fn stop(&mut self) -> Vec<InputEvent> {
        self.active_arrow_sequence.clear();
        self.current_arrow_index = 0;
        self.phase = PetTrainingPhase::Inactive;
        Vec::new()
    }

    /// Queues an observed dance arrow sequence for playback.
    pub fn load_arrow_sequence(&mut self, arrows: Vec<DanceArrow>, round: u32) {
        self.active_arrow_sequence = arrows;
        self.current_arrow_index = 0;
        self.phase = PetTrainingPhase::PlayingDanceGame {
            round,
            sequence_index: 0,
        };
    }

    /// Steps the pet training orchestrator forward by one discrete cycle.
    pub fn step(
        &mut self,
        now_ms: f64,
        current_energy: u32,
        kiosk_dialog_open: bool,
        game_playing: bool,
        snack_screen_visible: bool,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> PetTrainingOrchestratorStep {
        let mut events = Vec::new();
        let mut action_submitted = false;

        // 1. Supervisory Safety Interlock
        if !supervisor.may_dispatch(verified, false) {
            if self.phase != PetTrainingPhase::Inactive
                && self.phase != PetTrainingPhase::EnergyExhausted
            {
                self.phase = PetTrainingPhase::Paused;
            }
            return PetTrainingOrchestratorStep {
                phase: self.phase,
                events,
                rounds_won: self.current_rounds_won,
                game_xp: self.game_xp_awarded,
                snack_fed: self.selected_snack.as_ref().map(|s| s.name.clone()),
                snack_xp: self.snack_xp_awarded,
                action_submitted: false,
            };
        }

        // Resume from pause
        if self.phase == PetTrainingPhase::Paused {
            self.transition_to(PetTrainingPhase::EnteringKiosk, now_ms);
        }

        // 2. Training Lifecycle Execution
        match self.phase {
            PetTrainingPhase::Inactive => {
                // Standby
            }
            PetTrainingPhase::EnteringKiosk => {
                let entry_cost = self.config.pet_age.energy_cost();
                if current_energy < entry_cost {
                    self.transition_to(PetTrainingPhase::EnergyExhausted, now_ms);
                } else if kiosk_dialog_open {
                    self.transition_to(PetTrainingPhase::SelectingGame, now_ms);
                } else {
                    // Pulse 'X' to open kiosk
                    let key = self.config.interact_key_code;
                    events.push(InputEvent::KeyDown { key_code: key });
                    events.push(InputEvent::KeyUp { key_code: key });
                    action_submitted = true;
                    self.last_action_time_ms = now_ms;
                }
            }
            PetTrainingPhase::SelectingGame => {
                if game_playing {
                    self.transition_to(
                        PetTrainingPhase::PlayingDanceGame {
                            round: 1,
                            sequence_index: 0,
                        },
                        now_ms,
                    );
                } else {
                    // Click the game select button
                    let (x, y) = self.config.game_select_button;
                    events.push(InputEvent::MouseMove { x, y });
                    events.push(InputEvent::MouseDown { button: 1 });
                    events.push(InputEvent::MouseUp { button: 1 });
                    action_submitted = true;
                    self.last_action_time_ms = now_ms;
                }
            }
            PetTrainingPhase::PlayingDanceGame {
                round,
                sequence_index,
            } => {
                if snack_screen_visible {
                    self.transition_to(PetTrainingPhase::AwaitingSnackScreen, now_ms);
                } else if !self.active_arrow_sequence.is_empty()
                    && sequence_index < self.active_arrow_sequence.len()
                {
                    let elapsed = now_ms - self.last_action_time_ms;
                    if elapsed >= self.config.arrow_playback_interval_ms {
                        let arrow = self.active_arrow_sequence[sequence_index];
                        let key = arrow.key_code();
                        events.push(InputEvent::KeyDown { key_code: key });
                        events.push(InputEvent::KeyUp { key_code: key });
                        action_submitted = true;
                        self.last_action_time_ms = now_ms;

                        let next_index = sequence_index + 1;
                        if next_index >= self.active_arrow_sequence.len() {
                            // Round sequence finished
                            self.current_rounds_won = round;
                            self.transition_to(PetTrainingPhase::EvaluatingZeroWasteExit, now_ms);
                        } else {
                            self.phase = PetTrainingPhase::PlayingDanceGame {
                                round,
                                sequence_index: next_index,
                            };
                        }
                    }
                }
            }
            PetTrainingPhase::EvaluatingZeroWasteExit => {
                let decision = evaluate_dance_game_exit(self.current_rounds_won, self.config.goal);
                match decision {
                    PetGameExitDecision::ExitImmediately { xp_awarded, .. } => {
                        self.game_xp_awarded = xp_awarded;
                        self.transition_to(PetTrainingPhase::ZeroWasteExit, now_ms);
                    }
                    PetGameExitDecision::ContinuePlaying { .. } => {
                        // Advance to next round
                        let next_round = self.current_rounds_won + 1;
                        self.active_arrow_sequence.clear();
                        self.transition_to(
                            PetTrainingPhase::PlayingDanceGame {
                                round: next_round,
                                sequence_index: 0,
                            },
                            now_ms,
                        );
                    }
                    PetGameExitDecision::AvoidPickups { .. } => {
                        self.transition_to(PetTrainingPhase::AwaitingSnackScreen, now_ms);
                    }
                }
            }
            PetTrainingPhase::ZeroWasteExit => {
                if snack_screen_visible {
                    self.transition_to(PetTrainingPhase::AwaitingSnackScreen, now_ms);
                } else {
                    // Click skip or exit button to trigger immediate zero-waste completion
                    let (x, y) = self.config.skip_snack_button;
                    events.push(InputEvent::MouseMove { x, y });
                    events.push(InputEvent::MouseDown { button: 1 });
                    events.push(InputEvent::MouseUp { button: 1 });
                    action_submitted = true;
                    self.last_action_time_ms = now_ms;
                }
            }
            PetTrainingPhase::AwaitingSnackScreen => {
                if snack_screen_visible {
                    if self.config.snack_policy.authorized {
                        self.transition_to(PetTrainingPhase::FeedingSnack, now_ms);
                    } else {
                        // Snack feeding not authorized: click skip snack
                        let (x, y) = self.config.skip_snack_button;
                        events.push(InputEvent::MouseMove { x, y });
                        events.push(InputEvent::MouseDown { button: 1 });
                        events.push(InputEvent::MouseUp { button: 1 });
                        action_submitted = true;
                        self.total_runs_completed += 1;
                        self.transition_to(PetTrainingPhase::RunCompleted, now_ms);
                    }
                }
            }
            PetTrainingPhase::FeedingSnack => {
                // Select optimal snack conforming to policy
                if let Some(snack_idx) = self.select_optimal_snack_index() {
                    let snack = self.snack_inventory[snack_idx].clone();
                    let total_xp =
                        snack.total_xp(self.config.pet_school, &self.config.favorite_snack_class);
                    self.snack_xp_awarded = total_xp;
                    self.selected_snack = Some(snack);

                    // Deduct quantity
                    if self.snack_inventory[snack_idx].quantity > 0 {
                        self.snack_inventory[snack_idx].quantity -= 1;
                    }
                    self.transition_to(PetTrainingPhase::SnackFeedActuation, now_ms);
                } else {
                    // No valid snack found or reserve reached -> skip
                    let (x, y) = self.config.skip_snack_button;
                    events.push(InputEvent::MouseMove { x, y });
                    events.push(InputEvent::MouseDown { button: 1 });
                    events.push(InputEvent::MouseUp { button: 1 });
                    action_submitted = true;
                    self.total_runs_completed += 1;
                    self.transition_to(PetTrainingPhase::RunCompleted, now_ms);
                }
            }
            PetTrainingPhase::SnackFeedActuation => {
                // Click feed button
                let (x, y) = self.config.feed_button;
                events.push(InputEvent::MouseMove { x, y });
                events.push(InputEvent::MouseDown { button: 1 });
                events.push(InputEvent::MouseUp { button: 1 });
                action_submitted = true;
                self.total_runs_completed += 1;
                self.transition_to(PetTrainingPhase::RunCompleted, now_ms);
            }
            PetTrainingPhase::RunCompleted => {
                // Transition to inactive until next run triggered
                self.phase = PetTrainingPhase::Inactive;
            }
            PetTrainingPhase::EnergyExhausted => {
                // Standing by safely; energy depleted
            }
            PetTrainingPhase::Paused => {
                // Standing by safely while paused
            }
        }

        // Record telemetry receipt
        let receipt = PetTrainingStepReceipt {
            timestamp_ms: now_ms,
            phase: self.phase,
            energy_spent: self.config.pet_age.energy_cost(),
            rounds_won: self.current_rounds_won,
            game_xp_awarded: self.game_xp_awarded,
            snack_fed: self.selected_snack.as_ref().map(|s| s.name.clone()),
            snack_xp_awarded: self.snack_xp_awarded,
            total_xp_awarded: self.game_xp_awarded + self.snack_xp_awarded,
            zero_waste_exit_triggered: self.phase == PetTrainingPhase::ZeroWasteExit,
            action_submitted,
        };
        self.receipts.push(receipt);

        PetTrainingOrchestratorStep {
            phase: self.phase,
            events,
            rounds_won: self.current_rounds_won,
            game_xp: self.game_xp_awarded,
            snack_fed: self.selected_snack.as_ref().map(|s| s.name.clone()),
            snack_xp: self.snack_xp_awarded,
            action_submitted,
        }
    }

    /// Evaluates the snack inventory against the policy and pet preferences,
    /// returning the index of the optimal snack.
    pub fn select_optimal_snack_index(&self) -> Option<usize> {
        let policy = &self.config.snack_policy;
        if !policy.authorized {
            return None;
        }

        let mut best_idx = None;
        let mut best_score = -1.0;

        for (idx, snack) in self.snack_inventory.iter().enumerate() {
            // Check inventory quantity and reserve count
            if snack.quantity <= policy.reserve_count {
                continue;
            }
            // Check rank limit (mega snacks can be up to Rank 9 if allow_mega_snacks is true)
            let effective_max_rank = if policy.allow_mega_snacks {
                9
            } else {
                policy.max_snack_rank
            };
            if snack.rank > effective_max_rank {
                continue;
            }
            // Check mega snack protection
            if !policy.allow_mega_snacks && snack.base_xp >= 25 {
                continue;
            }

            let affinity =
                snack.evaluate_affinity(self.config.pet_school, &self.config.favorite_snack_class);
            let mut score = (snack.base_xp + affinity.bonus_xp()) as f64;

            // Priority stat bonus
            if let Some(target_stat) = policy.prioritize_stat {
                if snack.stat_boosts.iter().any(|(s, _)| *s == target_stat) {
                    score += 5.0;
                }
            }

            if score > best_score {
                best_score = score;
                best_idx = Some(idx);
            }
        }

        best_idx
    }

    fn transition_to(&mut self, new_phase: PetTrainingPhase, now_ms: f64) {
        self.phase = new_phase;
        self.phase_entered_at_ms = now_ms;
    }

    #[inline]
    pub fn phase(&self) -> PetTrainingPhase {
        self.phase
    }

    #[inline]
    pub fn config(&self) -> &PetPavilionConfig {
        &self.config
    }

    #[inline]
    pub fn config_mut(&mut self) -> &mut PetPavilionConfig {
        &mut self.config
    }

    #[inline]
    pub fn snack_inventory(&self) -> &[PetSnack] {
        &self.snack_inventory
    }

    #[inline]
    pub fn snack_inventory_mut(&mut self) -> &mut Vec<PetSnack> {
        &mut self.snack_inventory
    }

    #[inline]
    pub fn total_runs_completed(&self) -> u32 {
        self.total_runs_completed
    }

    #[inline]
    pub fn receipts(&self) -> &[PetTrainingStepReceipt] {
        &self.receipts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn starter_snacks() -> Vec<PetSnack> {
        vec![
            PetSnack::new(1, "Dr. Jalapeno", 5, MagicSchool::Fire, "Vegetable", 8)
                .with_boost(PetStatType::Strength, 3)
                .with_quantity(5),
            PetSnack::new(2, "Captain Canteloupe", 9, MagicSchool::Fire, "Fruit", 45)
                .with_boost(PetStatType::Will, 15)
                .with_quantity(3),
            PetSnack::new(3, "Golden Pizza", 4, MagicSchool::Myth, "Meal", 6)
                .with_boost(PetStatType::Agility, 2)
                .with_quantity(4),
        ]
    }

    fn build_test_orchestrator(
        authorized_snack: bool,
    ) -> (PetPavilionOrchestrator, DispatchSupervisor) {
        let mut config = PetPavilionConfig::default();
        config.snack_policy.authorized = authorized_snack;
        let orchestrator = PetPavilionOrchestrator::new(config, starter_snacks());
        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);
        (orchestrator, supervisor)
    }

    #[test]
    fn test_pet_snack_affinity_evaluation() {
        let canteloupe = PetSnack::new(2, "Captain Canteloupe", 9, MagicSchool::Fire, "Fruit", 45);
        // Fire pet loving Fruit -> Loved (+2 XP)
        assert_eq!(
            canteloupe.evaluate_affinity(MagicSchool::Fire, "Fruit"),
            SnackAffinity::Loved
        );
        assert_eq!(canteloupe.total_xp(MagicSchool::Fire, "Fruit"), 47);

        // Ice pet loving Fruit -> Liked (+1 XP from class)
        assert_eq!(
            canteloupe.evaluate_affinity(MagicSchool::Ice, "Fruit"),
            SnackAffinity::Liked
        );
        assert_eq!(canteloupe.total_xp(MagicSchool::Ice, "Fruit"), 46);

        // Ice pet loving Dessert -> Indifferent (+0 XP)
        assert_eq!(
            canteloupe.evaluate_affinity(MagicSchool::Ice, "Dessert"),
            SnackAffinity::Indifferent
        );
        assert_eq!(canteloupe.total_xp(MagicSchool::Ice, "Dessert"), 45);
    }

    #[test]
    fn test_orchestrator_initialization_and_kiosk_entry() {
        let (mut orch, sup) = build_test_orchestrator(false);
        assert_eq!(orch.phase(), PetTrainingPhase::Inactive);

        orch.start_training(50, 0.0);
        assert_eq!(orch.phase(), PetTrainingPhase::EnteringKiosk);

        // Step 1: Pulses 'X' to open kiosk
        let s1 = orch.step(50.0, 50, false, false, false, &sup, true);
        assert_eq!(s1.phase, PetTrainingPhase::EnteringKiosk);
        assert_eq!(
            s1.events,
            vec![
                InputEvent::KeyDown { key_code: 0x58 },
                InputEvent::KeyUp { key_code: 0x58 },
            ]
        );

        // Step 2: Kiosk open -> SelectingGame
        let s2 = orch.step(100.0, 50, true, false, false, &sup, true);
        assert_eq!(s2.phase, PetTrainingPhase::SelectingGame);
    }

    #[test]
    fn test_orchestrator_dance_game_arrow_playback_and_zero_waste_exit() {
        let (mut orch, sup) = build_test_orchestrator(false);
        orch.start_training(50, 0.0);

        // Advance to PlayingDanceGame
        orch.step(50.0, 50, true, true, false, &sup, true); // Enters game

        // Load 3 arrows for round 5 to hit MaxPetXp cap
        let arrows = vec![DanceArrow::Up, DanceArrow::Left, DanceArrow::Right];
        orch.load_arrow_sequence(arrows, 5);

        // Arrow 1: Up (0x26)
        let s1 = orch.step(500.0, 50, true, true, false, &sup, true);
        assert_eq!(
            s1.events,
            vec![
                InputEvent::KeyDown { key_code: 0x26 },
                InputEvent::KeyUp { key_code: 0x26 },
            ]
        );

        // Arrow 2: Left (0x25) after 400ms interval
        let s2 = orch.step(950.0, 50, true, true, false, &sup, true);
        assert_eq!(
            s2.events,
            vec![
                InputEvent::KeyDown { key_code: 0x25 },
                InputEvent::KeyUp { key_code: 0x25 },
            ]
        );

        // Arrow 3: Right (0x27)
        let s3 = orch.step(1400.0, 50, true, true, false, &sup, true);
        assert_eq!(
            s3.events,
            vec![
                InputEvent::KeyDown { key_code: 0x27 },
                InputEvent::KeyUp { key_code: 0x27 },
            ]
        );

        // Step past completion: 5 rounds reached -> ZeroWasteExit triggered (4 XP awarded)
        let s4 = orch.step(1500.0, 50, true, true, false, &sup, true);
        assert_eq!(s4.phase, PetTrainingPhase::ZeroWasteExit);
        assert_eq!(s4.game_xp, 4);
    }

    #[test]
    fn test_unauthorized_snack_feeding_is_strictly_skipped() {
        let (mut orch, sup) = build_test_orchestrator(false); // snack feeding NOT authorized
        orch.start_training(50, 0.0);

        // Fast forward to AwaitingSnackScreen with snack screen visible
        orch.phase = PetTrainingPhase::AwaitingSnackScreen;
        let step = orch.step(500.0, 50, false, false, true, &sup, true);

        // Verifies skip button was clicked, snack feeding was bypassed, and no snack was consumed
        assert_eq!(step.phase, PetTrainingPhase::RunCompleted);
        assert_eq!(step.snack_fed, None);
        assert_eq!(step.snack_xp, 0);
        assert_eq!(step.events.len(), 3); // MouseMove, MouseDown, MouseUp on skip button
    }

    #[test]
    fn test_authorized_snack_feeding_selects_optimal_affinity() {
        let (mut orch, sup) = build_test_orchestrator(true); // snack feeding authorized
        orch.config_mut().snack_policy.allow_mega_snacks = true;
        orch.start_training(50, 0.0);

        // Fast forward to AwaitingSnackScreen
        orch.phase = PetTrainingPhase::AwaitingSnackScreen;
        let s1 = orch.step(500.0, 50, false, false, true, &sup, true);
        assert_eq!(s1.phase, PetTrainingPhase::FeedingSnack);

        // Step 2: Evaluates optimal snack -> selects Captain Canteloupe (Rank 9, Loved: 45+2 = 47 XP)
        let s2 = orch.step(600.0, 50, false, false, true, &sup, true);
        assert_eq!(s2.phase, PetTrainingPhase::SnackFeedActuation);
        assert_eq!(s2.snack_fed, Some("Captain Canteloupe".to_string()));
        assert_eq!(s2.snack_xp, 47);

        // Step 3: Feeds snack
        let s3 = orch.step(700.0, 50, false, false, true, &sup, true);
        assert_eq!(s3.phase, PetTrainingPhase::RunCompleted);
        assert_eq!(orch.total_runs_completed(), 1);
    }

    #[test]
    fn test_orchestrator_energy_exhaustion_guard() {
        let (mut orch, sup) = build_test_orchestrator(false);
        // PetAge is Baby (2 energy required); player has only 1 energy
        orch.start_training(1, 0.0);
        assert_eq!(orch.phase(), PetTrainingPhase::EnergyExhausted);

        let step = orch.step(50.0, 1, false, false, false, &sup, true);
        assert_eq!(step.phase, PetTrainingPhase::EnergyExhausted);
        assert!(step.events.is_empty());
    }
}
