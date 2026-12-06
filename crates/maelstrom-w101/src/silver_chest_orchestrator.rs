//! `silver_chest_orchestrator`: Closed-loop World Silver Chest minigame puzzle solver & executor.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Autonomous Puzzle Solving:
//!    Coordinates the complete lifecycle of Silver Chest interactions across Wizard101 world zones:
//!    - Chest approach and interact key dispatch ('X' / `0x58`).
//!    - Puzzle type classification (`ShockALock`, `CatchAKey`, `LavaLock`, `PicturePuzzle`).
//!    - `ShockALock` (`MG_Shockalock.dll`): 2D circuit grid BFS pathfinding and tile rotation actuation.
//!    - `CatchAKey` (`MG_CatchAKey.dll`): Lateral basket tracking ('A'/'D'), dodging bomb hazards and collecting keys/clocks.
//!    - `LavaLock` (`MG_LavaLock.dll`): Pipe routing and Spacebar flow acceleration.
//!    - Reward window dismissal (Spacebar / Enter).
//! 2. Supervisory Safety Interlocks:
//!    Monitors `DispatchSupervisor`. If the supervisor enters a paused state (window focus loss,
//!    loading screen detection, human mouse movement), all held steering keys ('A'/'D') and mouse
//!    buttons are immediately released.
//! 3. Policy & Cooldown Gatekeeping:
//!    Enforces `SilverChestPolicy` retry caps (default 2 failures max) and lockout cooldowns (default 300s)
//!    to avoid bot-like repeated failure loops on corrupted or unsolvable chest puzzles.

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry,
};

/// The `w101.minigame.silver-chest` capability: advance the puzzle by one step.
pub struct SilverChestStep;

/// The arguments of [`SilverChestOrchestrator::step`].
pub struct SilverChestStepRequest<'a> {
    pub now_ms: f64,
    pub puzzle_screen_visible: bool,
    pub reward_screen_visible: bool,
    pub supervisor: &'a DispatchSupervisor,
    pub verified: bool,
}

impl Capability for SilverChestStep {
    const ID: &'static str = "w101.minigame.silver-chest";
    type Request<'a> = SilverChestStepRequest<'a>;
    type Response = SilverChestStepReceipt;
}

impl CapabilityProviderMut<SilverChestStep> for SilverChestOrchestrator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: SilverChestStepRequest<'_>) -> SilverChestStepReceipt {
        self.step(
            r.now_ms,
            r.puzzle_screen_visible,
            r.reward_screen_visible,
            r.supervisor,
            r.verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.minigame.silver-chest",
        inputs: &["puzzle-screen", "reward-screen", "supervisor"],
        outputs: &["input-events"],
        subscribes: &[DataTopic::Context, DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use crate::minigame_domain::{
    solve_catch_a_key_step, CatchAKeyAction, CatchAKeyFallingItem, SilverChestPolicy,
    SilverChestPuzzleType,
};

/// 4-bit port masks for circuit connections (North=1, East=2, South=4, West=8).
pub const PORT_NORTH: u8 = 1 << 0; // 1
pub const PORT_EAST: u8 = 1 << 1; // 2
pub const PORT_SOUTH: u8 = 1 << 2; // 4
pub const PORT_WEST: u8 = 1 << 3; // 8

/// Rotates a 4-bit port connection mask clockwise by `rotations` (0..4).
#[inline]
pub fn rotate_ports_cw(ports: u8, rotations: u8) -> u8 {
    let mut p = ports & 0x0F;
    let r = rotations % 4;
    for _ in 0..r {
        p = ((p << 1) & 0x0F) | ((p >> 3) & 0x01);
    }
    p
}

/// Returns the opposite port direction for adjacency checking.
#[inline]
pub const fn opposite_port(port: u8) -> u8 {
    match port {
        PORT_NORTH => PORT_SOUTH,
        PORT_EAST => PORT_WEST,
        PORT_SOUTH => PORT_NORTH,
        PORT_WEST => PORT_EAST,
        _ => 0,
    }
}

/// Basic tile shape in ShockALock circuit grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShockALockTileType {
    Empty,
    Straight,  // Base: North | South (5)
    Corner,    // Base: North | East (3)
    TJunction, // Base: North | East | South (7)
    Cross,     // Base: North | East | South | West (15)
    Source,    // Fixed power terminal
    Sink,      // Fixed target terminal
}

impl ShockALockTileType {
    /// Returns the base unrotated 4-bit port bitmask for this tile type.
    pub const fn base_ports(&self) -> u8 {
        match self {
            ShockALockTileType::Empty => 0,
            ShockALockTileType::Straight => PORT_NORTH | PORT_SOUTH,
            ShockALockTileType::Corner => PORT_NORTH | PORT_EAST,
            ShockALockTileType::TJunction => PORT_NORTH | PORT_EAST | PORT_SOUTH,
            ShockALockTileType::Cross => PORT_NORTH | PORT_EAST | PORT_SOUTH | PORT_WEST,
            ShockALockTileType::Source => PORT_SOUTH,
            ShockALockTileType::Sink => PORT_NORTH,
        }
    }
}

/// Discrete tile state in a ShockALock grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShockALockTile {
    pub tile_type: ShockALockTileType,
    pub current_rotation: u8, // 0..4 clockwise turns
    pub fixed: bool,          // Fixed terminals cannot be rotated by player clicks
}

impl ShockALockTile {
    pub fn new(tile_type: ShockALockTileType, current_rotation: u8, fixed: bool) -> Self {
        Self {
            tile_type,
            current_rotation: current_rotation % 4,
            fixed,
        }
    }

    /// Computes active port connection mask given current rotation.
    #[inline]
    pub fn active_ports(&self) -> u8 {
        rotate_ports_cw(self.tile_type.base_ports(), self.current_rotation)
    }

    /// Computes active port connection mask for an arbitrary test rotation.
    #[inline]
    pub fn ports_with_rotation(&self, rotation: u8) -> u8 {
        rotate_ports_cw(self.tile_type.base_ports(), rotation)
    }
}

/// 2D ShockALock circuit grid state and solver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShockALockState {
    pub rows: usize,
    pub cols: usize,
    pub grid: Vec<Vec<ShockALockTile>>,
    pub source_pos: (usize, usize),
    pub sink_pos: (usize, usize),
}

impl ShockALockState {
    /// Creates a new ShockALock puzzle grid.
    pub fn new(
        rows: usize,
        cols: usize,
        grid: Vec<Vec<ShockALockTile>>,
        source_pos: (usize, usize),
        sink_pos: (usize, usize),
    ) -> Self {
        Self {
            rows,
            cols,
            grid,
            source_pos,
            sink_pos,
        }
    }

    /// Checks if a valid, continuous circuit path connects `source_pos` to `sink_pos`.
    pub fn is_circuit_complete(&self) -> bool {
        if self.source_pos.0 >= self.rows || self.source_pos.1 >= self.cols {
            return false;
        }

        let mut visited = vec![vec![false; self.cols]; self.rows];
        let mut queue = VecDeque::new();

        queue.push_back(self.source_pos);
        visited[self.source_pos.0][self.source_pos.1] = true;

        while let Some((r, c)) = queue.pop_front() {
            if (r, c) == self.sink_pos {
                return true;
            }

            let current_ports = self.grid[r][c].active_ports();

            // Check 4 cardinal neighbors
            let neighbors: [((usize, usize), u8, u8); 4] = [
                ((r.wrapping_sub(1), c), PORT_NORTH, PORT_SOUTH),
                ((r, c + 1), PORT_EAST, PORT_WEST),
                ((r + 1, c), PORT_SOUTH, PORT_NORTH),
                ((r, c.wrapping_sub(1)), PORT_WEST, PORT_EAST),
            ];

            for &((nr, nc), my_port, neighbor_port) in &neighbors {
                if nr < self.rows && nc < self.cols && !visited[nr][nc] {
                    if (current_ports & my_port) != 0 {
                        let neighbor_active = self.grid[nr][nc].active_ports();
                        if (neighbor_active & neighbor_port) != 0 {
                            visited[nr][nc] = true;
                            queue.push_back((nr, nc));
                        }
                    }
                }
            }
        }

        false
    }

    /// Solves the circuit using BFS path search across possible tile orientations.
    /// Returns a list of `((row, col), clicks_needed)` to complete the circuit from source to sink.
    pub fn solve_circuit(&self) -> Option<Vec<((usize, usize), u8)>> {
        if self.is_circuit_complete() {
            return Some(Vec::new());
        }

        // BFS across grid paths from source to sink
        // Node: (current_pos, path_taken)
        let mut queue = VecDeque::new();
        let mut visited = vec![vec![false; self.cols]; self.rows];

        queue.push_back((self.source_pos, vec![self.source_pos]));
        visited[self.source_pos.0][self.source_pos.1] = true;

        let mut found_path = None;

        while let Some(((r, c), path)) = queue.pop_front() {
            if (r, c) == self.sink_pos {
                found_path = Some(path);
                break;
            }

            let deltas: [(isize, isize); 4] = [(-1, 0), (0, 1), (1, 0), (0, -1)];
            for (dr, dc) in deltas {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if nr >= 0 && nr < self.rows as isize && nc >= 0 && nc < self.cols as isize {
                    let (unr, unc) = (nr as usize, nc as usize);
                    if !visited[unr][unc]
                        && self.grid[unr][unc].tile_type != ShockALockTileType::Empty
                    {
                        visited[unr][unc] = true;
                        let mut next_path = path.clone();
                        next_path.push((unr, unc));
                        queue.push_back(((unr, unc), next_path));
                    }
                }
            }
        }

        let path = found_path?;
        let mut solution = Vec::new();

        // For each tile on the path, determine required entry and exit ports
        for i in 0..path.len() {
            let (r, c) = path[i];
            let tile = &self.grid[r][c];
            if tile.fixed {
                continue;
            }

            let mut required_ports = 0u8;

            // Port to previous step
            if i > 0 {
                let (pr, pc) = path[i - 1];
                if pr < r {
                    required_ports |= PORT_NORTH;
                } else if pr > r {
                    required_ports |= PORT_SOUTH;
                } else if pc < c {
                    required_ports |= PORT_WEST;
                } else if pc > c {
                    required_ports |= PORT_EAST;
                }
            }

            // Port to next step
            if i + 1 < path.len() {
                let (nr, nc) = path[i + 1];
                if nr < r {
                    required_ports |= PORT_NORTH;
                } else if nr > r {
                    required_ports |= PORT_SOUTH;
                } else if nc < c {
                    required_ports |= PORT_WEST;
                } else if nc > c {
                    required_ports |= PORT_EAST;
                }
            }

            // Find rotation that satisfies required_ports with minimum clicks
            let mut best_clicks: Option<u8> = None;
            for rot in 0..4 {
                let ports = tile.ports_with_rotation(rot);
                if (ports & required_ports) == required_ports {
                    let clicks = (rot + 4 - tile.current_rotation) % 4;
                    if best_clicks.is_none_or(|best| clicks < best) {
                        best_clicks = Some(clicks);
                    }
                }
            }

            if let Some(clicks) = best_clicks {
                if clicks > 0 {
                    solution.push(((r, c), clicks));
                }
            } else {
                return None; // Tile shape cannot accommodate entry and exit
            }
        }

        Some(solution)
    }
}

/// Lifecycle phase of an autonomous Silver Chest solving session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SilverChestPhase {
    /// Inactive standby; no silver chest puzzle engaged.
    Inactive,
    /// Interacting with the chest entity ('X' pulse).
    InteractingWithChest,
    /// Waiting for the chest minigame screen to open.
    AwaitingPuzzleOpen,
    /// Actively solving a ShockALock circuit puzzle.
    SolvingShockALock,
    /// Actively solving a CatchAKey falling object game.
    SolvingCatchAKey,
    /// Actively solving a LavaLock pipe routing game.
    SolvingLavaLock,
    /// Chest puzzle solved; awaiting reward dialog dismissal.
    AwaitingRewardDismissal,
    /// Silver chest puzzle completed and rewards claimed.
    ChestCompleted,
    /// Silver chest puzzle failed or timed out.
    ChestFailed,
    /// Locked out due to consecutive failure policy cap.
    CooldownLockout { remaining_cooldown_ms: f64 },
    /// Supervisory pause (loading screen, window blur, or human mouse activity).
    Paused,
}

/// Configuration settings for the silver chest orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SilverChestConfig {
    /// Virtual key code to interact with the chest (default: 'X' / 0x58).
    pub interact_key_code: u32,
    /// Key to steer basket left in CatchAKey (default: 'A' / 0x41).
    pub steer_left_key: u32,
    /// Key to steer basket right in CatchAKey (default: 'D' / 0x44).
    pub steer_right_key: u32,
    /// Key to dismiss reward dialog (default: Spacebar / 0x20).
    pub dismiss_key_code: u32,
    /// Maximum duration allowed for puzzle execution before timing out (default: 45,000 ms).
    pub puzzle_timeout_ms: f64,
    /// Minimum interval between discrete solver actions (default: 120 ms).
    pub action_interval_ms: f64,
    /// Silver chest retry policy and cooldown.
    pub policy: SilverChestPolicy,
    /// Screen coordinate origin of the puzzle grid `(x, y)` (default: (500, 300)).
    pub grid_origin: (i32, i32),
    /// Pitch between tile centers `(pitch_x, pitch_y)` (default: (75, 75)).
    pub grid_tile_pitch: (i32, i32),
    /// CatchAKey target score to consider the chest won (default: 100).
    pub catch_a_key_target_score: u32,
}

impl Default for SilverChestConfig {
    fn default() -> Self {
        Self {
            interact_key_code: 0x58, // VK_X
            steer_left_key: 0x41,    // 'A'
            steer_right_key: 0x44,   // 'D'
            dismiss_key_code: 0x20,  // VK_SPACE
            puzzle_timeout_ms: 45_000.0,
            action_interval_ms: 120.0,
            policy: SilverChestPolicy::default(),
            grid_origin: (500, 300),
            grid_tile_pitch: (75, 75),
            catch_a_key_target_score: 100,
        }
    }
}

/// Receipt generated by stepping the silver chest orchestrator forward one cycle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SilverChestStepReceipt {
    pub phase: SilverChestPhase,
    pub events: Vec<InputEvent>,
    pub action_submitted: bool,
    pub puzzle_type: Option<SilverChestPuzzleType>,
    pub score: u32,
    pub time_remaining_ms: f64,
}

/// End-to-end autonomous Silver Chest puzzle solver and session orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SilverChestOrchestrator {
    config: SilverChestConfig,
    phase: SilverChestPhase,
    active_puzzle: Option<SilverChestPuzzleType>,
    shock_state: Option<ShockALockState>,
    pending_clicks: Vec<((i32, i32), u8)>, // ((screen_x, screen_y), clicks_left)
    basket_x: f64,                         // Normalized 0.0..=1.0 for CatchAKey
    active_falling_items: Vec<CatchAKeyFallingItem>,
    current_score: u32,
    held_steer_key: Option<u32>,
    session_start_time_ms: f64,
    last_action_time_ms: f64,
    cooldown_expiry_time_ms: f64,
    total_chests_opened: u32,
    total_chests_failed: u32,
}

impl SilverChestOrchestrator {
    /// Creates a new `SilverChestOrchestrator`.
    pub fn new(config: SilverChestConfig) -> Self {
        Self {
            config,
            phase: SilverChestPhase::Inactive,
            active_puzzle: None,
            shock_state: None,
            pending_clicks: Vec::new(),
            basket_x: 0.5,
            active_falling_items: Vec::new(),
            current_score: 0,
            held_steer_key: None,
            session_start_time_ms: 0.0,
            last_action_time_ms: 0.0,
            cooldown_expiry_time_ms: 0.0,
            total_chests_opened: 0,
            total_chests_failed: 0,
        }
    }

    /// Whether the orchestrator is permitted to attempt opening a silver chest under current policy and cooldown.
    pub fn can_attempt_chest(&self, now_ms: f64) -> bool {
        if now_ms < self.cooldown_expiry_time_ms {
            return false;
        }
        self.config.policy.can_retry()
    }

    /// Initiates a silver chest interaction session.
    pub fn start(
        &mut self,
        puzzle_hint: Option<SilverChestPuzzleType>,
        now_ms: f64,
    ) -> Result<(), &'static str> {
        if !self.can_attempt_chest(now_ms) {
            let remaining = (self.cooldown_expiry_time_ms - now_ms).max(0.0);
            self.phase = SilverChestPhase::CooldownLockout {
                remaining_cooldown_ms: remaining,
            };
            return Err("Silver chest policy retry cap exhausted or cooldown active");
        }

        self.phase = SilverChestPhase::InteractingWithChest;
        self.active_puzzle = puzzle_hint;
        self.shock_state = None;
        self.pending_clicks.clear();
        self.basket_x = 0.5;
        self.active_falling_items.clear();
        self.current_score = 0;
        self.held_steer_key = None;
        self.session_start_time_ms = now_ms;
        self.last_action_time_ms = 0.0;
        Ok(())
    }

    /// Loads an observed ShockALock circuit state and prepares click coordinates.
    pub fn load_shock_a_lock(&mut self, state: ShockALockState) {
        if let Some(solution) = state.solve_circuit() {
            let mut clicks = Vec::new();
            for ((r, c), count) in solution {
                let sx = self.config.grid_origin.0 + (c as i32 * self.config.grid_tile_pitch.0);
                let sy = self.config.grid_origin.1 + (r as i32 * self.config.grid_tile_pitch.1);
                clicks.push(((sx, sy), count));
            }
            self.pending_clicks = clicks;
        }
        self.shock_state = Some(state);
        self.active_puzzle = Some(SilverChestPuzzleType::ShockALock);
        self.phase = SilverChestPhase::SolvingShockALock;
    }

    /// Updates CatchAKey observation with current basket coordinate and falling items.
    pub fn update_catch_a_key(
        &mut self,
        basket_x: f64,
        items: Vec<CatchAKeyFallingItem>,
        score: u32,
    ) {
        self.basket_x = basket_x.clamp(0.0, 1.0);
        self.active_falling_items = items;
        self.current_score = score;
        self.active_puzzle = Some(SilverChestPuzzleType::CatchAKey);
        if self.phase == SilverChestPhase::AwaitingPuzzleOpen
            || self.phase == SilverChestPhase::InteractingWithChest
        {
            self.phase = SilverChestPhase::SolvingCatchAKey;
        }
    }

    /// Stops or cancels silver chest solving, releasing any held steering keys.
    pub fn stop(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        if let Some(key) = self.held_steer_key.take() {
            events.push(InputEvent::KeyUp { key_code: key });
        }
        self.phase = SilverChestPhase::Inactive;
        self.active_puzzle = None;
        self.pending_clicks.clear();
        events
    }

    /// Steps the silver chest orchestrator forward by one discrete cycle.
    pub fn step(
        &mut self,
        now_ms: f64,
        puzzle_screen_visible: bool,
        reward_screen_visible: bool,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> SilverChestStepReceipt {
        let mut events = Vec::new();
        let mut action_submitted = false;

        // 1. Supervisory Safety Interlock
        if !supervisor.may_dispatch(verified, false) {
            if let Some(key) = self.held_steer_key.take() {
                events.push(InputEvent::KeyUp { key_code: key });
            }
            if self.phase != SilverChestPhase::Inactive
                && !matches!(self.phase, SilverChestPhase::CooldownLockout { .. })
            {
                self.phase = SilverChestPhase::Paused;
            }
            return SilverChestStepReceipt {
                phase: self.phase.clone(),
                events,
                action_submitted: false,
                puzzle_type: self.active_puzzle,
                score: self.current_score,
                time_remaining_ms: (self.config.puzzle_timeout_ms
                    - (now_ms - self.session_start_time_ms))
                    .max(0.0),
            };
        }

        // Resume from pause
        if self.phase == SilverChestPhase::Paused {
            if reward_screen_visible {
                self.phase = SilverChestPhase::AwaitingRewardDismissal;
            } else if puzzle_screen_visible {
                if let Some(puzzle) = self.active_puzzle {
                    self.phase = match puzzle {
                        SilverChestPuzzleType::ShockALock => SilverChestPhase::SolvingShockALock,
                        SilverChestPuzzleType::CatchAKey => SilverChestPhase::SolvingCatchAKey,
                        SilverChestPuzzleType::LavaLock => SilverChestPhase::SolvingLavaLock,
                        _ => SilverChestPhase::AwaitingPuzzleOpen,
                    };
                } else {
                    self.phase = SilverChestPhase::AwaitingPuzzleOpen;
                }
            } else {
                self.phase = SilverChestPhase::InteractingWithChest;
            }
        }

        // Check puzzle timeout
        if self.phase != SilverChestPhase::Inactive
            && self.phase != SilverChestPhase::ChestCompleted
            && self.phase != SilverChestPhase::ChestFailed
            && !matches!(self.phase, SilverChestPhase::CooldownLockout { .. })
            && (now_ms - self.session_start_time_ms) > self.config.puzzle_timeout_ms
        {
            if let Some(key) = self.held_steer_key.take() {
                events.push(InputEvent::KeyUp { key_code: key });
            }
            self.total_chests_failed += 1;
            let locked_out = self.config.policy.record_failure();
            if locked_out {
                self.cooldown_expiry_time_ms =
                    now_ms + (self.config.policy.cooldown_ttl_seconds as f64 * 1000.0);
                self.phase = SilverChestPhase::CooldownLockout {
                    remaining_cooldown_ms: self.config.policy.cooldown_ttl_seconds as f64 * 1000.0,
                };
            } else {
                self.phase = SilverChestPhase::ChestFailed;
            }
            return SilverChestStepReceipt {
                phase: self.phase.clone(),
                events,
                action_submitted: false,
                puzzle_type: self.active_puzzle,
                score: self.current_score,
                time_remaining_ms: 0.0,
            };
        }

        // 2. Lifecycle Phase Execution
        match self.phase.clone() {
            SilverChestPhase::Inactive
            | SilverChestPhase::ChestCompleted
            | SilverChestPhase::ChestFailed => {
                // Standby
            }
            SilverChestPhase::CooldownLockout { .. } => {
                let remaining = (self.cooldown_expiry_time_ms - now_ms).max(0.0);
                if remaining <= 0.0 {
                    self.config.policy.current_attempts = 0;
                    self.phase = SilverChestPhase::Inactive;
                } else {
                    self.phase = SilverChestPhase::CooldownLockout {
                        remaining_cooldown_ms: remaining,
                    };
                }
            }
            SilverChestPhase::InteractingWithChest => {
                if puzzle_screen_visible {
                    if let Some(puzzle) = self.active_puzzle {
                        self.phase = match puzzle {
                            SilverChestPuzzleType::ShockALock => {
                                SilverChestPhase::SolvingShockALock
                            }
                            SilverChestPuzzleType::CatchAKey => SilverChestPhase::SolvingCatchAKey,
                            SilverChestPuzzleType::LavaLock => SilverChestPhase::SolvingLavaLock,
                            _ => SilverChestPhase::AwaitingPuzzleOpen,
                        };
                    } else {
                        self.phase = SilverChestPhase::AwaitingPuzzleOpen;
                    }
                } else if (now_ms - self.last_action_time_ms) >= self.config.action_interval_ms {
                    let key = self.config.interact_key_code;
                    events.push(InputEvent::KeyDown { key_code: key });
                    events.push(InputEvent::KeyUp { key_code: key });
                    action_submitted = true;
                    self.last_action_time_ms = now_ms;
                }
            }
            SilverChestPhase::AwaitingPuzzleOpen => {
                if reward_screen_visible {
                    self.phase = SilverChestPhase::AwaitingRewardDismissal;
                } else if puzzle_screen_visible {
                    if let Some(puzzle) = self.active_puzzle {
                        self.phase = match puzzle {
                            SilverChestPuzzleType::ShockALock => {
                                SilverChestPhase::SolvingShockALock
                            }
                            SilverChestPuzzleType::CatchAKey => SilverChestPhase::SolvingCatchAKey,
                            SilverChestPuzzleType::LavaLock => SilverChestPhase::SolvingLavaLock,
                            _ => SilverChestPhase::AwaitingPuzzleOpen,
                        };
                    }
                }
            }
            SilverChestPhase::SolvingShockALock => {
                if reward_screen_visible {
                    self.phase = SilverChestPhase::AwaitingRewardDismissal;
                } else if !self.pending_clicks.is_empty() {
                    if (now_ms - self.last_action_time_ms) >= self.config.action_interval_ms {
                        let ((x, y), ref mut clicks_left) = self.pending_clicks[0];
                        events.push(InputEvent::MouseMove { x, y });
                        events.push(InputEvent::MouseDown { button: 1 });
                        events.push(InputEvent::MouseUp { button: 1 });
                        action_submitted = true;
                        self.last_action_time_ms = now_ms;

                        *clicks_left = clicks_left.saturating_sub(1);
                        if *clicks_left == 0 {
                            self.pending_clicks.remove(0);
                        }
                    }
                } else if puzzle_screen_visible {
                    // All pending clicks done; check if circuit complete or awaiting server win signal
                    if let Some(ref state) = self.shock_state {
                        if state.is_circuit_complete() {
                            self.phase = SilverChestPhase::AwaitingRewardDismissal;
                        }
                    }
                }
            }
            SilverChestPhase::SolvingCatchAKey => {
                if reward_screen_visible
                    || self.current_score >= self.config.catch_a_key_target_score
                {
                    if let Some(key) = self.held_steer_key.take() {
                        events.push(InputEvent::KeyUp { key_code: key });
                    }
                    self.phase = SilverChestPhase::AwaitingRewardDismissal;
                } else {
                    let action =
                        solve_catch_a_key_step(self.basket_x, &self.active_falling_items, 0.08);
                    match action {
                        CatchAKeyAction::MoveLeft => {
                            if self.held_steer_key != Some(self.config.steer_left_key) {
                                if let Some(old_key) = self.held_steer_key.take() {
                                    events.push(InputEvent::KeyUp { key_code: old_key });
                                }
                                events.push(InputEvent::KeyDown {
                                    key_code: self.config.steer_left_key,
                                });
                                self.held_steer_key = Some(self.config.steer_left_key);
                                action_submitted = true;
                            }
                            self.basket_x = (self.basket_x - 0.02).max(0.0);
                        }
                        CatchAKeyAction::MoveRight => {
                            if self.held_steer_key != Some(self.config.steer_right_key) {
                                if let Some(old_key) = self.held_steer_key.take() {
                                    events.push(InputEvent::KeyUp { key_code: old_key });
                                }
                                events.push(InputEvent::KeyDown {
                                    key_code: self.config.steer_right_key,
                                });
                                self.held_steer_key = Some(self.config.steer_right_key);
                                action_submitted = true;
                            }
                            self.basket_x = (self.basket_x + 0.02).min(1.0);
                        }
                        CatchAKeyAction::Stay => {
                            if let Some(key) = self.held_steer_key.take() {
                                events.push(InputEvent::KeyUp { key_code: key });
                                action_submitted = true;
                            }
                        }
                    }
                }
            }
            SilverChestPhase::SolvingLavaLock => {
                if reward_screen_visible {
                    self.phase = SilverChestPhase::AwaitingRewardDismissal;
                } else if (now_ms - self.last_action_time_ms) >= self.config.action_interval_ms {
                    // Spacebar fast-forward flow
                    events.push(InputEvent::KeyDown { key_code: 0x20 });
                    events.push(InputEvent::KeyUp { key_code: 0x20 });
                    action_submitted = true;
                    self.last_action_time_ms = now_ms;
                }
            }
            SilverChestPhase::AwaitingRewardDismissal => {
                if !reward_screen_visible && !puzzle_screen_visible {
                    self.total_chests_opened += 1;
                    self.config.policy.current_attempts = 0; // Reset consecutive failures on success
                    self.phase = SilverChestPhase::ChestCompleted;
                } else if (now_ms - self.last_action_time_ms) >= self.config.action_interval_ms {
                    let key = self.config.dismiss_key_code;
                    events.push(InputEvent::KeyDown { key_code: key });
                    events.push(InputEvent::KeyUp { key_code: key });
                    action_submitted = true;
                    self.last_action_time_ms = now_ms;
                }
            }
            SilverChestPhase::Paused => {}
        }

        let time_remaining =
            (self.config.puzzle_timeout_ms - (now_ms - self.session_start_time_ms)).max(0.0);

        SilverChestStepReceipt {
            phase: self.phase.clone(),
            events,
            action_submitted,
            puzzle_type: self.active_puzzle,
            score: self.current_score,
            time_remaining_ms: time_remaining,
        }
    }

    #[inline]
    pub fn phase(&self) -> &SilverChestPhase {
        &self.phase
    }

    #[inline]
    pub fn config(&self) -> &SilverChestConfig {
        &self.config
    }

    #[inline]
    pub fn total_chests_opened(&self) -> u32 {
        self.total_chests_opened
    }

    #[inline]
    pub fn total_chests_failed(&self) -> u32 {
        self.total_chests_failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minigame_domain::CatchAKeyItemKind;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    #[test]
    fn test_rotate_ports_cw() {
        // North (1) -> East (2) -> South (4) -> West (8) -> North (1)
        assert_eq!(rotate_ports_cw(PORT_NORTH, 0), PORT_NORTH);
        assert_eq!(rotate_ports_cw(PORT_NORTH, 1), PORT_EAST);
        assert_eq!(rotate_ports_cw(PORT_NORTH, 2), PORT_SOUTH);
        assert_eq!(rotate_ports_cw(PORT_NORTH, 3), PORT_WEST);
        assert_eq!(rotate_ports_cw(PORT_NORTH, 4), PORT_NORTH);

        // Corner (North | East = 3) -> (East | South = 6)
        assert_eq!(
            rotate_ports_cw(PORT_NORTH | PORT_EAST, 1),
            PORT_EAST | PORT_SOUTH
        );
    }

    #[test]
    fn test_shock_a_lock_circuit_solving_and_completion() {
        // 3x1 vertical grid: Source at (0, 0) emitting SOUTH, Straight at (1, 0), Sink at (2, 0) accepting NORTH
        // Straight tile initialized horizontally (EAST | WEST = 10, rot 1). It needs 1 click to become NORTH | SOUTH (rot 2).
        let grid = vec![
            vec![ShockALockTile::new(ShockALockTileType::Source, 0, true)], // South
            vec![ShockALockTile::new(ShockALockTileType::Straight, 1, false)], // East | West
            vec![ShockALockTile::new(ShockALockTileType::Sink, 0, true)],   // North
        ];

        let mut state = ShockALockState::new(3, 1, grid, (0, 0), (2, 0));
        assert!(!state.is_circuit_complete());

        // Solve circuit
        let solution = state.solve_circuit().expect("Expected solution");
        assert_eq!(solution.len(), 1);
        assert_eq!(solution[0].0, (1, 0));
        assert_eq!(solution[0].1, 1); // 1 click: (1 + 1) % 4 = 2 (North | South)

        // Apply solution
        state.grid[1][0].current_rotation = (state.grid[1][0].current_rotation + solution[0].1) % 4;
        assert!(state.is_circuit_complete());
    }

    #[test]
    fn test_silver_chest_orchestrator_initialization_and_interact() {
        let config = SilverChestConfig::default();
        let mut orch = SilverChestOrchestrator::new(config);
        assert_eq!(*orch.phase(), SilverChestPhase::Inactive);

        orch.start(Some(SilverChestPuzzleType::ShockALock), 0.0)
            .expect("Start should succeed");
        assert_eq!(*orch.phase(), SilverChestPhase::InteractingWithChest);

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Step 1: Interacting sends 'X' key pulse
        let rec1 = orch.step(150.0, false, false, &supervisor, true);
        assert_eq!(rec1.phase, SilverChestPhase::InteractingWithChest);
        assert!(rec1
            .events
            .contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // Step 2: Puzzle screen opens
        let rec2 = orch.step(200.0, true, false, &supervisor, true);
        assert_eq!(rec2.phase, SilverChestPhase::SolvingShockALock);
    }

    #[test]
    fn test_silver_chest_orchestrator_catch_a_key_solving_and_dodge() {
        let config = SilverChestConfig::default();
        let mut orch = SilverChestOrchestrator::new(config);
        orch.start(Some(SilverChestPuzzleType::CatchAKey), 0.0)
            .unwrap();

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Transition into SolvingCatchAKey
        let _ = orch.step(50.0, true, false, &supervisor, true);
        assert_eq!(*orch.phase(), SilverChestPhase::SolvingCatchAKey);

        // Falling key to the right at x=0.75 (basket at x=0.50)
        let item = CatchAKeyFallingItem {
            kind: CatchAKeyItemKind::SkeletonKey { rank: 1 },
            x: 0.75,
            y: 0.80,
            speed_y: 0.1,
        };
        orch.update_catch_a_key(0.50, vec![item], 10);

        let rec = orch.step(100.0, true, false, &supervisor, true);
        assert_eq!(rec.phase, SilverChestPhase::SolvingCatchAKey);
        assert!(rec.events.contains(&InputEvent::KeyDown { key_code: 0x44 })); // Steer right 'D'
    }

    #[test]
    fn test_silver_chest_supervisory_pause_releases_held_keys() {
        let config = SilverChestConfig::default();
        let mut orch = SilverChestOrchestrator::new(config);
        orch.start(Some(SilverChestPuzzleType::CatchAKey), 0.0)
            .unwrap();

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Steering right
        let item = CatchAKeyFallingItem {
            kind: CatchAKeyItemKind::SkeletonKey { rank: 1 },
            x: 0.80,
            y: 0.70,
            speed_y: 0.1,
        };
        orch.update_catch_a_key(0.50, vec![item], 0);
        let _ = orch.step(50.0, true, false, &supervisor, true);

        // Supervisor loses verification -> pause
        let pause_rec = orch.step(100.0, true, false, &supervisor, false);
        assert_eq!(pause_rec.phase, SilverChestPhase::Paused);
        assert!(pause_rec
            .events
            .contains(&InputEvent::KeyUp { key_code: 0x44 }));
    }

    #[test]
    fn test_silver_chest_policy_lockout_on_exhausted_retries() {
        let mut config = SilverChestConfig::default();
        config.policy.max_retries = 1;
        config.puzzle_timeout_ms = 100.0;
        config.policy.cooldown_ttl_seconds = 60;

        let mut orch = SilverChestOrchestrator::new(config);
        orch.start(None, 0.0).unwrap();

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Exceed timeout (150ms > 100ms)
        let rec = orch.step(150.0, false, false, &supervisor, true);
        assert!(matches!(
            rec.phase,
            SilverChestPhase::CooldownLockout { .. }
        ));
        assert_eq!(orch.total_chests_failed(), 1);

        // Starting another chest while in lockout is rejected
        assert!(orch.start(None, 160.0).is_err());
    }
}
