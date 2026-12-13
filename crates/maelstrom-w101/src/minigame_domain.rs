//! `minigame_domain`: Deterministic rules, thresholds, energy costs, and zero-waste exit logic.
//!
//! Models Pet Pavilion mini-games, Fairegrounds recovery, Silver Chest puzzle locks,
//! and the exact Wizard101 damage stack calculation pipeline.
//!
//! Status (audit 2026-11-20): a draft transcription of `docs/W101_ONBOARDING_CONTEXT_CORPUS.md`, an unsourced
//! AI-generated specification, and nothing outside this module's tests calls it. A cross-check against the
//! official player guide found the energy costs, the 4/8 XP cap, the 70-snack threshold and the Promenade XP
//! value unsupported and the Maze input string contradicted (corrected below); the item docs say which.
//!
//! Follows `Facts ≠ Authority ≠ Actions`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.minigame.rules",
        inputs: &["pet-age", "game-kind", "puzzle-state"],
        outputs: &["exit-decision", "steer-action"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Pet age bracket determining energy expenditure per mini-game run. The official player guide lists the ranks
/// Baby, Teen, Adult, Ancient, Epic and Mega; `Ultra` is not on that page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PetAgeBracket {
    Baby,
    Teen,
    Adult,
    Ancient,
    Epic,
    Mega,
    Ultra,
}

impl PetAgeBracket {
    /// Draft energy cost per Pet Pavilion mini-game run for this pet age. The 2..14 progression comes from the
    /// unsourced onboarding page: the official guide says only that training games need Energy, and the live
    /// dance-entry code reads the cost the game displays (`txtEnergyCost`) instead of using a table.
    pub fn energy_cost(&self) -> u32 {
        match self {
            PetAgeBracket::Baby => 2,
            PetAgeBracket::Teen => 4,
            PetAgeBracket::Adult => 6,
            PetAgeBracket::Ancient => 8,
            PetAgeBracket::Epic => 10,
            PetAgeBracket::Mega => 12,
            PetAgeBracket::Ultra => 14,
        }
    }

    /// Draft maximum base Pet XP per run: 4, or 8 with Double Pet XP. Both numbers are unsourced, the bracket is
    /// ignored, and Double Pet XP is documented only as a past member event (February 2015, see
    /// `docs/W101_PET_SNACK_RESEARCH_20261108.md`), not a standing mode.
    pub fn max_base_xp(&self, is_double_pet_xp: bool) -> u32 {
        if is_double_pet_xp {
            8
        } else {
            4
        }
    }
}

/// Pet training kiosk runtime configuration extracted from `PetGameKioskWindow` (L167408 in `all-matched-decompiled.c`).
/// Prioritizes dynamic observation of the client's `txtEnergyCost` control node over synthetic age-bracket tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PetKioskConfig {
    pub observed_energy_cost: Option<u32>,
}

impl PetKioskConfig {
    pub const fn new() -> Self {
        Self {
            observed_energy_cost: None,
        }
    }

    pub const fn from_observed_cost(cost: u32) -> Self {
        Self {
            observed_energy_cost: Some(cost),
        }
    }

    /// Resolves actual entry energy cost, prioritizing dynamically observed `txtEnergyCost` from UI,
    /// falling back to the age bracket estimate when unobserved.
    pub fn resolve_energy_cost(&self, age: PetAgeBracket) -> u32 {
        match self.observed_energy_cost {
            Some(cost) => cost,
            None => age.energy_cost(),
        }
    }
}

/// Automation viability tier for mini-games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AutomationPriorityTier {
    Tier1Recommended,
    Tier2ViableFallback,
    Tier3Constrained,
    Tier4Deprioritized,
    Excluded,
}

/// Canonical Pet Pavilion mini-games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PetPavilionMiniGame {
    DanceGame,
    GobblerDrop,
    MazeGame,
    CannonGame,
    GrumpyGobblers,
    WayOfNinjaPig,
    /// Choo-Choo Zoo rail routing game (`MG_ChooChooZoo.dll`).
    ChooChooZoo,
}

impl PetPavilionMiniGame {
    /// Returns the automation priority tier.
    pub fn priority_tier(&self) -> AutomationPriorityTier {
        match self {
            PetPavilionMiniGame::DanceGame => AutomationPriorityTier::Tier1Recommended,
            PetPavilionMiniGame::GobblerDrop
            | PetPavilionMiniGame::MazeGame
            | PetPavilionMiniGame::ChooChooZoo => AutomationPriorityTier::Tier2ViableFallback,
            PetPavilionMiniGame::CannonGame => AutomationPriorityTier::Tier3Constrained,
            PetPavilionMiniGame::GrumpyGobblers => AutomationPriorityTier::Tier4Deprioritized,
            PetPavilionMiniGame::WayOfNinjaPig => AutomationPriorityTier::Excluded,
        }
    }

    /// Whether this mini-game is recommended for unattended routine execution.
    pub fn is_recommended_for_automation(&self) -> bool {
        matches!(
            self.priority_tier(),
            AutomationPriorityTier::Tier1Recommended | AutomationPriorityTier::Tier2ViableFallback
        )
    }

    /// Primary input mechanics descriptor. The official guide lists arrow keys for the dance and drop games,
    /// arrow keys plus the mouse for the maze, and arrow keys, a power gauge and Space or Fire for the cannon
    /// games; no pet game is documented as using WASD.
    pub fn input_modality(&self) -> &'static str {
        match self {
            PetPavilionMiniGame::DanceGame => "DirectionalArrowKeys(Up, Down, Left, Right)",
            PetPavilionMiniGame::GobblerDrop => "LateralTracking(Left, Right)",
            PetPavilionMiniGame::MazeGame => "2DGridNavigation(ArrowKeysAndMouse)",
            PetPavilionMiniGame::CannonGame => "AimAngleAndPowerMeter",
            PetPavilionMiniGame::GrumpyGobblers => "SlingshotTrajectoryAngle",
            PetPavilionMiniGame::WayOfNinjaPig => "3DPlatformerLocomotion",
            PetPavilionMiniGame::ChooChooZoo => "TrackSwitchClickAndSpaceSpeedToggle",
        }
    }
}

/// Goal mode for a Pet Pavilion mini-game run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PetGameGoal {
    /// Win counting for event milestones (e.g. Pet Promenade: 3 of 5 rounds in Dance Game).
    PromenadeWinOnly,
    /// Full Pet XP training (requires hitting 4 XP threshold).
    MaxPetXp,
}

/// Evaluator recommendation for mini-game execution and zero-waste exit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PetGameExitDecision {
    /// Goal not yet reached; continue active play.
    ContinuePlaying { current_progress: f64 },
    /// Score threshold reached; exit immediately to prevent zero-XP wasted runtime.
    ExitImmediately { reason: String, xp_awarded: u32 },
    /// In progress, but explicitly avoid prolonging pickups (e.g., +10s clocks).
    AvoidPickups {
        pickup_name: String,
        current_progress: f64,
    },
}

/// Zero-waste exit evaluator for the Pet Dance Game.
///
/// It sees only the rounds won. The official guide says the game ends after 5 rounds or 3 failures, so
/// `ContinuePlaying` can be returned for a game that has already ended in failure. The 3-round Promenade rule
/// and the XP values (2 for Promenade, 4 for a full game) are unsourced; the 4 is a constant, not a reading.
pub fn evaluate_dance_game_exit(rounds_won: u32, goal: PetGameGoal) -> PetGameExitDecision {
    match goal {
        PetGameGoal::PromenadeWinOnly => {
            if rounds_won >= 3 {
                PetGameExitDecision::ExitImmediately {
                    reason: String::from("Pet Promenade win condition met (3 of 5 rounds won)"),
                    xp_awarded: 2, // Partial XP on 3 rounds
                }
            } else {
                PetGameExitDecision::ContinuePlaying {
                    current_progress: rounds_won as f64 / 3.0,
                }
            }
        }
        PetGameGoal::MaxPetXp => {
            if rounds_won >= 5 {
                PetGameExitDecision::ExitImmediately {
                    reason: String::from("Maximum 4 XP threshold reached (5 of 5 rounds won)"),
                    xp_awarded: 4,
                }
            } else {
                PetGameExitDecision::ContinuePlaying {
                    current_progress: rounds_won as f64 / 5.0,
                }
            }
        }
    }
}

/// Zero-waste exit evaluator for the Pet Maze Game.
///
/// The 70-snack threshold, the "+10s Clock" pickup and the 4 XP are unsourced: the official guide says only to
/// collect as much food as possible before time runs out while avoiding the ghosts. Below the threshold the
/// result is always `AvoidPickups`, whatever the count.
pub fn evaluate_maze_game_exit(snacks_collected: u32) -> PetGameExitDecision {
    const MAZE_MAX_SNACK_THRESHOLD: u32 = 70;
    if snacks_collected >= MAZE_MAX_SNACK_THRESHOLD {
        PetGameExitDecision::ExitImmediately {
            reason: String::from(
                "Maximum 70 snacks collected (4 XP hard cap reached); stop to allow timer expiry",
            ),
            xp_awarded: 4,
        }
    } else {
        PetGameExitDecision::AvoidPickups {
            pickup_name: String::from("+10s Clock"),
            current_progress: snacks_collected as f64 / MAZE_MAX_SNACK_THRESHOLD as f64,
        }
    }
}

/// Zero-waste exit evaluator for Gobbler Drop (the official guide calls it the Pet Drop Game).
///
/// The comparison is inclusive, so a zero target is met by any score and exits at once. The 4 XP is a constant
/// and the target score has no source.
pub fn evaluate_gobbler_drop_exit(current_score: u32, target_score: u32) -> PetGameExitDecision {
    if current_score >= target_score {
        PetGameExitDecision::ExitImmediately {
            reason: String::from(
                "Score threshold reached; skip clock pickups to let timer expire cleanly",
            ),
            xp_awarded: 4,
        }
    } else {
        // Here `current_score < target_score`, so the target is positive and the ratio is below 1.
        PetGameExitDecision::ContinuePlaying {
            current_progress: current_score as f64 / target_score as f64,
        }
    }
}

/// Fairegrounds mini-games backed by native client DLLs or game modules.
/// Grounded in decompile audit (`DECOMPILE-AUDIT-01.md` §4.1) against installed `Bin\MG_*.dll`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FairegroundsMiniGame {
    PotionMotion, // MG_PotionMotion.dll
    DoodleDug,
    SkullRiders,
    HotAir,   // Retained for backwards-compatibility; aliases to HotShots
    HotShots, // MG_HotShots.dll
    SorceryStones,
    Concentration, // MG_concentration.dll
    DuelingDiego,  // MG_Dueling_Diego.dll
}

impl FairegroundsMiniGame {
    /// Whether concluding this mini-game fully restores player mana and potion bottles (always `true`, without
    /// per-game evidence).
    pub fn refills_mana_and_potions_on_exit(&self) -> bool {
        true
    }
}

/// Silver Chest world puzzle mechanics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SilverChestPuzzleType {
    /// 2D tile rotation grid connecting circuit power source to target sink (`MG_Shockalock.dll`).
    ShockALock,
    /// 2D falling object catcher collecting keys/clocks and dodging bombs via A/D lateral basket movement (`MG_CatchAKey.dll`).
    CatchAKey,
    /// 8x4 pipe routing grid with directional lava flow and spacebar acceleration (`MG_LavaLock.dll`).
    LavaLock,
    /// 2D tile-swapping image reconstruction puzzle (`MG_PicturePuzzle.dll`).
    PicturePuzzle,
    /// Lemuria falling object puzzle with falling stalactite stun hazards (`MG_LemuriaGame.dll`).
    LemuriaFallingObject,
}

/// Item dropped from the top of the screen in CatchAKey / KeyCatcher (`MG_CatchAKey.dll`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CatchAKeyItemKind {
    SkeletonKey { rank: u8 }, // CAC_Skeleton_Key_1..9: +Points & combo
    Clock,                    // CAC_Clock: +Time
    Ice,                      // CAC_Ice / CAC_Frozen: freezes basket
    Bomb,                     // CAC_Bomb / CAC_Explosion: -Points, breaks combo
}

/// Dynamic falling object instance in the CatchAKey playing field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatchAKeyFallingItem {
    pub kind: CatchAKeyItemKind,
    pub x: f64, // Normalized horizontal position 0.0..=1.0
    pub y: f64, // Normalized vertical position (0.0 = top, 1.0 = bottom basket line)
    pub speed_y: f64,
}

/// Lateral basket movement action dispatched to CatchAKey (`VK_LEFT`/`'A'` or `VK_RIGHT`/`'D'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CatchAKeyAction {
    MoveLeft,  // VK_LEFT (0x25) or 'A' (0x41)
    MoveRight, // VK_RIGHT (0x27) or 'D' (0x44)
    Stay,      // Key up (releases lateral steering)
}

/// Solver logic for CatchAKey minigame (`MG_CatchAKey.dll`).
/// Given current basket horizontal coordinate `basket_x` (0.0..=1.0) and active falling items,
/// steers horizontally towards reachable positive items (keys, clocks) while actively dodging bombs.
pub fn solve_catch_a_key_step(
    basket_x: f64,
    falling_items: &[CatchAKeyFallingItem],
    basket_half_width: f64,
) -> CatchAKeyAction {
    if falling_items.is_empty() {
        return CatchAKeyAction::Stay;
    }

    // 1. Safety check: identify immediate bomb threats near basket height
    let immediate_threat = falling_items.iter().find(|item| {
        item.kind == CatchAKeyItemKind::Bomb
            && item.y >= 0.65
            && item.y <= 1.05
            && (item.x - basket_x).abs() < (basket_half_width + 0.05)
    });

    if let Some(bomb) = immediate_threat {
        // Dodge away from the bomb
        if bomb.x > basket_x {
            return CatchAKeyAction::MoveLeft;
        } else {
            return CatchAKeyAction::MoveRight;
        }
    }

    // 2. Target acquisition: prioritize lowest reachable positive item (Key or Clock)
    let mut candidate_targets: Vec<&CatchAKeyFallingItem> = falling_items
        .iter()
        .filter(|item| {
            matches!(
                item.kind,
                CatchAKeyItemKind::SkeletonKey { .. } | CatchAKeyItemKind::Clock
            ) && item.y <= 1.0
        })
        .collect();

    if candidate_targets.is_empty() {
        return CatchAKeyAction::Stay;
    }

    // Sort by y descending (lowest/closest to basket line first)
    candidate_targets.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap_or(core::cmp::Ordering::Equal));
    let target = candidate_targets[0];

    let dx = target.x - basket_x;
    if dx.abs() <= (basket_half_width * 0.5) {
        CatchAKeyAction::Stay
    } else if dx < 0.0 {
        CatchAKeyAction::MoveLeft
    } else {
        CatchAKeyAction::MoveRight
    }
}

/// Pipe segment type in LavaLock 8x4 grid (`MG_LavaLock.dll`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LavaLockPipeType {
    Empty,
    Straight, // North-South or East-West
    Elbow,    // 90° corner
    Cross,    // 4-way cross
    TPipe,    // 3-way T-junction
    Source,   // Lava inflow port
    Sink,     // Target chest unlock sink
}

/// LavaLock 8x4 puzzle grid state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LavaLockState {
    pub grid: [[LavaLockPipeType; 8]; 4],
    pub rotations: [[u8; 8]; 4], // 0: 0°, 1: 90°, 2: 180°, 3: 270°
    pub is_circuit_complete: bool,
}

impl LavaLockState {
    pub fn new() -> Self {
        Self {
            grid: [[LavaLockPipeType::Empty; 8]; 4],
            rotations: [[0; 8]; 4],
            is_circuit_complete: false,
        }
    }

    /// Whether VK_SPACE acceleration can be dispatched to fast-forward lava flow.
    pub fn can_accelerate_flow(&self) -> bool {
        self.is_circuit_complete
    }
}

impl Default for LavaLockState {
    fn default() -> Self {
        Self::new()
    }
}

/// 2D tile-swapping image reconstruction puzzle (`MG_PicturePuzzle.dll`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PicturePuzzleState {
    pub rows: usize,
    pub cols: usize,
    pub current_tiles: Vec<usize>, // Tile index currently occupying slot 0..(rows*cols)
}

/// Swap proposal action for PicturePuzzle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PicturePuzzleSwapAction {
    pub slot_a: usize,
    pub slot_b: usize,
}

impl PicturePuzzleState {
    pub fn new(rows: usize, cols: usize, current_tiles: Vec<usize>) -> Self {
        Self {
            rows,
            cols,
            current_tiles,
        }
    }

    /// Whether all tiles are in their canonical index position.
    pub fn is_solved(&self) -> bool {
        self.current_tiles
            .iter()
            .enumerate()
            .all(|(idx, &tile)| idx == tile)
    }

    /// Computes the next optimal tile swap using permutation cycle decomposition.
    pub fn solve_next_swap(&self) -> Option<PicturePuzzleSwapAction> {
        for (slot, &tile) in self.current_tiles.iter().enumerate() {
            if tile != slot {
                return Some(PicturePuzzleSwapAction {
                    slot_a: slot,
                    slot_b: tile,
                });
            }
        }
        None
    }
}

/// Lemuria falling puzzle hazard item (`MG_LemuriaGame.dll`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LemuriaItemKind {
    StalactiteHazard, // DDS falling stalactite causing momentary freeze/stun
    KeyItem,          // Objective collection item
}

/// Operational policy tracker for World Silver Chests.
///
/// `max_retries` is exhausted by that many failures, so the default of 2 allows two attempts in total (it matches
/// "fails twice", not one attempt plus two retries). The onboarding page's cooldown table of coordinates is not
/// implemented: only `cooldown_ttl_seconds` is carried (the pack's `cooldown_ms` / 1000), and `record_failure`
/// returns `true` at the cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SilverChestPolicy {
    pub max_retries: u32,
    pub current_attempts: u32,
    pub cooldown_ttl_seconds: u32,
}

/// The silver-chest policy as the pack stores it (`pet_and_chest_catalog.json`
/// `silver_chest_policy`): a retry cap and a cooldown, no runtime counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SilverChestPackPolicy {
    /// Failed attempts allowed before lockout.
    pub max_retries: u32,
    /// Lockout length in milliseconds.
    pub cooldown_ms: u32,
}

impl From<&SilverChestPolicy> for SilverChestPackPolicy {
    fn from(p: &SilverChestPolicy) -> Self {
        Self {
            max_retries: p.max_retries,
            cooldown_ms: p.cooldown_ttl_seconds.saturating_mul(1000),
        }
    }
}

/// W101's silver-chest policy: the pack file itself (`games/w101/pet_and_chest_catalog.json`,
/// `/silver_chest_policy`), also mounted as `/policy/silver_chest` tags for the neutral
/// `retry_lockout` rung program. The cap and cooldown are read from it, never repeated here.
pub const PACK_CHEST_CATALOG: &str = include_str!("../../../games/w101/pet_and_chest_catalog.json");

impl Default for SilverChestPolicy {
    /// The W101 pack's policy. If the embedded file ever fails to parse, the cap is 0, so
    /// `can_retry` is false and no chest is attempted on a guessed limit.
    fn default() -> Self {
        Self::from_pack_policy(PACK_CHEST_CATALOG).unwrap_or_else(|_| Self::new(0, 0))
    }
}

impl SilverChestPolicy {
    /// The policy read from a catalog's `/silver_chest_policy` (`max_retries`, `cooldown_ms`).
    /// Errors if a key is missing, negative or not a whole number.
    pub fn from_pack_policy(raw: &str) -> Result<Self, String> {
        let tags = maelstrom_core::policy_tables::policy_tags_from_json(
            raw,
            "/silver_chest_policy",
            "silver_chest",
        )?;
        let get = |key: &str| -> Result<u32, String> {
            let name =
                maelstrom_core::native_lexicon::skeleton_tag_name("/policy/silver_chest", key);
            let v = tags
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| *v)
                .ok_or_else(|| alloc::format!("silver chest policy has no '{key}'"))?;
            // `f64::fract` needs std; a round trip through u32 checks wholeness in no_std.
            let whole = v as u32;
            if !(0.0..=f64::from(u32::MAX)).contains(&v) || f64::from(whole) != v {
                return Err(alloc::format!("silver chest policy '{key}' is {v}"));
            }
            Ok(whole)
        };
        Ok(Self::new(get("max_retries")?, get("cooldown_ms")? / 1000))
    }

    pub fn new(max_retries: u32, cooldown_ttl_seconds: u32) -> Self {
        Self {
            max_retries,
            current_attempts: 0,
            cooldown_ttl_seconds,
        }
    }

    /// Whether another attempt is permissible under the retry cap policy.
    pub fn can_retry(&self) -> bool {
        self.current_attempts < self.max_retries
    }

    /// Records an attempt failure; returns true if retry cap is exhausted and cooldown required.
    pub fn record_failure(&mut self) -> bool {
        self.current_attempts = self.current_attempts.saturating_add(1);
        !self.can_retry()
    }
}

/// Dueling Diego action modality and virtual key bindings.
/// Grounded in `MG_Dueling_Diego.dll` `MiniGameTest::vfunction4` (18000a480) & `vfunction3` (18000a240).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DuelingDiegoAction {
    /// Move Left (WM_KEYDOWN VK_LEFT = 0x25, keyup halts horizontal drift).
    MoveLeft,
    /// Move Right (WM_KEYDOWN VK_RIGHT = 0x27, keyup halts horizontal drift).
    MoveRight,
    /// Stop lateral movement (WM_KEYUP on VK_LEFT/VK_RIGHT sets velocity to 0).
    HaltMovement,
    /// Jump (WM_KEYDOWN VK_SPACE = 0x20 triggers `Jump_Diego`).
    Jump,
    /// High slash / strike (WM_KEYDOWN 'A' = 0x41 triggers action 3).
    HighSlash,
    /// Mid thrust / strike (WM_KEYDOWN 'D' = 0x44 triggers action 4).
    MidThrust,
    /// Low slash / strike (WM_KEYDOWN 'S' = 0x53 triggers action 5).
    LowSlash,
    /// Mouse primary action (WM_LBUTTONDOWN = 0x201 in vfunction3).
    MouseClickPrimary { x: i32, y: i32 },
    /// Mouse secondary action (WM_RBUTTONDOWN = 0x204 in vfunction3).
    MouseClickSecondary,
}

impl DuelingDiegoAction {
    /// Returns the Win32 virtual key code corresponding to this keyboard action.
    pub const fn virtual_key_code(&self) -> Option<u32> {
        match self {
            DuelingDiegoAction::MoveLeft => Some(0x25),
            DuelingDiegoAction::MoveRight => Some(0x27),
            DuelingDiegoAction::Jump => Some(0x20),
            DuelingDiegoAction::HighSlash => Some(0x41),
            DuelingDiegoAction::MidThrust => Some(0x44),
            DuelingDiegoAction::LowSlash => Some(0x53),
            _ => None,
        }
    }
}

/// Dueling Diego gameplay state tracking.
/// Grounded in `MG_Dueling_Diego.dll` exported globals and state offsets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuelingDiegoState {
    /// Horizontal movement direction (-1 = left, 0 = idle, 1 = right; DAT_18001ce48).
    pub move_direction: i8,
    /// In-air jump flag (1 = jumping, 0 = grounded; DAT_18001ce4c).
    pub is_jumping: bool,
    /// Obfuscated minigame score (XOR 0x54545454).
    pub obfuscated_score: u32,
    /// Real decoded score.
    pub score: u32,
}

impl Default for DuelingDiegoState {
    fn default() -> Self {
        Self::new()
    }
}

impl DuelingDiegoState {
    pub fn new() -> Self {
        Self {
            move_direction: 0,
            is_jumping: false,
            obfuscated_score: MINIGAME_SCORE_XOR_MASK,
            score: 0,
        }
    }

    pub fn apply_action(&mut self, action: DuelingDiegoAction) {
        match action {
            DuelingDiegoAction::MoveLeft => self.move_direction = -1,
            DuelingDiegoAction::MoveRight => self.move_direction = 1,
            DuelingDiegoAction::HaltMovement => self.move_direction = 0,
            DuelingDiegoAction::Jump => self.is_jumping = true,
            _ => {}
        }
    }

    pub fn update_score(&mut self, new_score: u32) {
        self.score = new_score;
        self.obfuscated_score = encode_minigame_score(new_score);
    }
}

/// Choo-Choo Zoo gameplay state tracking.
/// Grounded in `MG_ChooChooZoo.dll` `MiniGameTest::vfunction4` (1800042e0) & `vfunction3` (180004070).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChooChooZooState {
    /// Train speed toggle state (toggled via VK_SPACE keyup 0x101 or speed switch click).
    pub speed_switch_active: bool,
    /// Track switch active state.
    pub track_switch_state: u8,
    /// Obfuscated minigame score (XOR 0x54545454).
    pub obfuscated_score: u32,
    /// Real decoded score.
    pub score: u32,
}

impl Default for ChooChooZooState {
    fn default() -> Self {
        Self::new()
    }
}

impl ChooChooZooState {
    pub fn new() -> Self {
        Self {
            speed_switch_active: false,
            track_switch_state: 0,
            obfuscated_score: MINIGAME_SCORE_XOR_MASK,
            score: 0,
        }
    }

    /// Toggles the train speed switch (`Media\SpeedSwitchToggle.wav`).
    pub fn toggle_speed_switch(&mut self) {
        self.speed_switch_active = !self.speed_switch_active;
    }

    pub fn update_score(&mut self, new_score: u32) {
        self.score = new_score;
        self.obfuscated_score = encode_minigame_score(new_score);
    }
}

/// Hot Shots cannon aim and fire state.
/// Grounded in `MG_HotShots.dll` `HotShot::vfunction3` (180007ce0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HotShotsState {
    /// Aim coordinates `(x, y)` from mouse position.
    pub aim_coordinates: (f32, f32),
    /// Whether the projectile is currently in flight (fired on WM_LBUTTONUP = 0x202).
    pub projectile_in_flight: bool,
    /// Obfuscated minigame score (XOR 0x54545454).
    pub obfuscated_score: u32,
    /// Real decoded score.
    pub score: u32,
}

impl Default for HotShotsState {
    fn default() -> Self {
        Self::new()
    }
}

impl HotShotsState {
    pub fn new() -> Self {
        Self {
            aim_coordinates: (0.0, 0.0),
            projectile_in_flight: false,
            obfuscated_score: MINIGAME_SCORE_XOR_MASK,
            score: 0,
        }
    }

    pub fn set_aim(&mut self, x: f32, y: f32) {
        self.aim_coordinates = (x, y);
    }

    pub fn fire_projectile(&mut self) {
        self.projectile_in_flight = true;
    }

    pub fn update_score(&mut self, new_score: u32) {
        self.score = new_score;
        self.obfuscated_score = encode_minigame_score(new_score);
    }
}

/// Initial canary / score XOR mask grounded across all 6 decompiled minigame DLLs
/// (`MG_CatchAKey.dll`, `MG_LavaLock.dll`, `MG_PicturePuzzle.dll`, `MG_Shockalock.dll`,
/// `MG_Dueling_Diego.dll`, `MG_HotShots.dll`).
pub const MINIGAME_SCORE_XOR_MASK: u32 = 0x54545454;

/// De-obfuscates raw 32-bit score from minigame DLL memory.
///
/// Grounded in all 6 decompiled minigame DLLs where scores are obfuscated
/// with a byte-swapped XOR `0x54` mask and canary initialized to `0x54545454` (which decodes to 0).
#[inline]
pub fn decode_minigame_score(raw: u32) -> u32 {
    let b0 = (raw & 0xff) as u8;
    let b1 = ((raw >> 8) & 0xff) as u8;
    let b2 = ((raw >> 16) & 0xff) as u8;
    let b3 = ((raw >> 24) & 0xff) as u8;
    (((b1 ^ 0x54) as u32) << 24)
        | (((b0 ^ 0x54) as u32) << 16)
        | (((b2 ^ 0x54) as u32) << 8)
        | ((b3 ^ 0x54) as u32)
}

/// Obfuscates score into raw 32-bit integer matching minigame memory representation.
#[inline]
pub fn encode_minigame_score(score: u32) -> u32 {
    let s_b3 = ((score >> 24) & 0xff) as u8;
    let s_b2 = ((score >> 16) & 0xff) as u8;
    let s_b1 = ((score >> 8) & 0xff) as u8;
    let s_b0 = (score & 0xff) as u8;
    let b1 = s_b3 ^ 0x54;
    let b0 = s_b2 ^ 0x54;
    let b2 = s_b1 ^ 0x54;
    let b3 = s_b0 ^ 0x54;
    (b0 as u32) | ((b1 as u32) << 8) | ((b2 as u32) << 16) | ((b3 as u32) << 24)
}

/// Cantrip field magic chest types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CantripChestType {
    Solo,
    ThreeLock { required_wizards: usize },
}

impl CantripChestType {
    /// Evaluates if the chest can be safely unlocked based on nearby verified player count. Only the head count is
    /// modelled; the page's 5-second simultaneous-cast window is not, and the chest rules have no source.
    pub fn can_attempt(&self, nearby_verified_players: usize) -> bool {
        match self {
            CantripChestType::Solo => true,
            CantripChestType::ThreeLock { required_wizards } => {
                // Total wizards available = 1 (player) + nearby_verified_players
                (nearby_verified_players + 1) >= *required_wizards
            }
        }
    }
}

/// Input vector for a draft multiplicative damage pipeline. The stage order and the combination rules are not
/// verified against the game, and the numbers in this module's tests are invented fixtures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DamagePipelineInputs {
    pub base_damage: f64,
    pub enchant_damage: f64,
    pub gear_damage_percent: f64,
    pub flat_damage: f64,
    pub aura_multiplier: f64,
    pub charms_lifo: Vec<f64>,
    pub global_bubble_multiplier: f64,
    pub wards_lifo: Vec<f64>,
    pub critical_multiplier: f64,
    pub enemy_resist: f64,
    pub player_pierce: f64,
}

impl DamagePipelineInputs {
    pub fn new(base_damage: f64) -> Self {
        Self {
            base_damage,
            enchant_damage: 0.0,
            gear_damage_percent: 0.0,
            flat_damage: 0.0,
            aura_multiplier: 0.0,
            charms_lifo: Vec::new(),
            global_bubble_multiplier: 0.0,
            wards_lifo: Vec::new(),
            critical_multiplier: 1.0,
            enemy_resist: 0.0,
            player_pierce: 0.0,
        }
    }
}

/// Calculates spell damage through a draft multiplicative pipeline (the stage order is not verified against the
/// game; the module's tests compare the function with its own arithmetic on invented inputs):
///
/// $$\text{Damage} = \left\lfloor \left(\text{Base} + \text{Enchant}\right) \times \left(1.0 + \text{Gear\%}\right) + \text{FlatDmg} \right\rfloor \times \left(1.0 + \text{Aura}\right) \times \prod \left(1.0 + \text{Charm}\right) \times \left(1.0 + \text{Global}\right) \times \prod \left(1.0 + \text{Ward}\right) \times \text{CritMult} \times \left(1.0 - R_{\text{eff}}\right)$$
///
/// where `R_eff = max(Resist - Pierce, 0)` when `Resist > 0` and `R_eff = Resist` otherwise: pierce cancels
/// positive resist but never creates a boost, and a negative resist (an enemy weakness) amplifies the damage.
/// The last factor is floored at 0 and the result is rounded to the nearest integer.
///
/// Things the names suggest but the code does not do: `charms_lifo` and `wards_lifo` are multiplied together,
/// so the order of each list has no effect (no stack order is modelled), and a `critical_multiplier` below 1.0
/// is treated as 1.0.
pub fn calculate_pipeline_damage(inputs: &DamagePipelineInputs) -> u32 {
    if inputs.base_damage <= 0.0 {
        return 0;
    }

    // 1. Base + Enchant with Gear% and Flat Damage floor
    let base_plus_enchant = (inputs.base_damage + inputs.enchant_damage).max(0.0);
    let gear_factor = 1.0 + inputs.gear_damage_percent;
    let pre_buff_dmg = (base_plus_enchant * gear_factor + inputs.flat_damage).floor();

    if pre_buff_dmg <= 0.0 {
        return 0;
    }

    let mut running_damage = pre_buff_dmg;

    // 2. Aura multiplier
    running_damage *= 1.0 + inputs.aura_multiplier;

    // 3. Charms (Blades & Weaknesses in LIFO order)
    for charm in &inputs.charms_lifo {
        running_damage *= (1.0 + charm).max(0.0);
    }

    // 4. Global field bubble multiplier
    running_damage *= 1.0 + inputs.global_bubble_multiplier;

    // 5. Wards (Traps & Shields in LIFO order)
    for ward in &inputs.wards_lifo {
        running_damage *= (1.0 + ward).max(0.0);
    }

    // 6. Critical multiplier
    running_damage *= inputs.critical_multiplier.max(1.0);

    // 7. Enemy Resist mitigated by Player Pierce (or amplified by natural Boost)
    let effective_resist = if inputs.enemy_resist > 0.0 {
        (inputs.enemy_resist - inputs.player_pierce).max(0.0)
    } else {
        inputs.enemy_resist
    };
    let resist_factor = (1.0 - effective_resist).max(0.0);
    running_damage *= resist_factor;

    running_damage.round().max(0.0) as u32
}
