//! `maelstrom_vm`: The core Rust-principled Maelstrom Virtual Machine, ownership-enforced
//! `CommandSink`, reusable mechanical kernels, and declarative `GamePack` contract.
//!
//! Operates on Rust's own constraints rather than per-game hardcoded state machines:
//! 1. **Single Ownership & RAII Cleanup (`InputLatchTracker` + `CommandSink`)**:
//!    Kernels cannot emit `InputEvent`s directly; they must borrow a `CommandSink<'a>` only
//!    obtainable via `MaelstromLease::acquire(...)`. If `DispatchSupervisor` blocks or
//!    `SafetyVetoFilter` triggers, all held latches release automatically before returning `Err`.
//! 2. **Parametric Reusable Kernels (`CueSequenceKernel`, `InterceptLaneKernel`, `GridCircuit`,
//!    `CooldownPolicyState`)**:
//!    Mini-games and world routines compile down to shared mathematical mechanics + config rather
//!    than separate state machines per activity.
//! 3. **Declarative `GamePack` & `ActivitySpec`**:
//!    Games (e.g. Wizard101) register configuration tables and domain evaluators onto Maelstrom,
//!    never duplicating input dispatch, safety vetoes, key latching, or BFS/intercept solvers.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.vm.command-sink",
        inputs: &["game-pack", "leases"],
        outputs: &["permitted-commands"],
        subscribes: &[crate::data_service::DataTopic::Actions, crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::dispatch_supervisor::DispatchSupervisor;
use crate::safety_veto::{SafetyVetoFilter, SafetyVetoOutcome};
use crate::viewport_grid::NormalizedPoint;
use crate::InputEvent;

// ---------------------------------------------------------------------------
// 1. Ownership-Enforced Input Latching & CommandSink
// ---------------------------------------------------------------------------

/// Tracks every physical keyboard key and mouse button currently held by an engine/program.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputLatchTracker {
    held_keys: Vec<u32>,
    held_buttons: Vec<u8>,
}

impl InputLatchTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_clean(&self) -> bool {
        self.held_keys.is_empty() && self.held_buttons.is_empty()
    }

    pub fn held_keys(&self) -> &[u32] {
        &self.held_keys
    }

    pub fn held_buttons(&self) -> &[u8] {
        &self.held_buttons
    }

    pub fn push_key_down(&mut self, key_code: u32, out: &mut Vec<InputEvent>) -> bool {
        if !self.held_keys.contains(&key_code) {
            self.held_keys.push(key_code);
            out.push(InputEvent::KeyDown { key_code });
            true
        } else {
            false
        }
    }

    pub fn release_key(&mut self, key_code: u32, out: &mut Vec<InputEvent>) -> bool {
        if let Some(pos) = self.held_keys.iter().position(|k| *k == key_code) {
            self.held_keys.remove(pos);
            out.push(InputEvent::KeyUp { key_code });
            true
        } else {
            false
        }
    }

    /// Holds `target_vk` exclusively among held keys (releasing prior keys first if different).
    pub fn set_exclusive_held_key(
        &mut self,
        target_vk: Option<u32>,
        out: &mut Vec<InputEvent>,
    ) -> bool {
        let mut changed = false;
        let to_release: Vec<u32> = self
            .held_keys
            .iter()
            .copied()
            .filter(|k| Some(*k) != target_vk)
            .collect();
        for old_k in to_release {
            if self.release_key(old_k, out) {
                changed = true;
            }
        }
        if let Some(vk) = target_vk {
            if self.push_key_down(vk, out) {
                changed = true;
            }
        }
        changed
    }

    pub fn release_all(&mut self, out: &mut Vec<InputEvent>) {
        for key_code in self.held_keys.drain(..) {
            out.push(InputEvent::KeyUp { key_code });
        }
        for button in self.held_buttons.drain(..) {
            out.push(InputEvent::MouseUp { button });
        }
    }

    pub fn release_all_vec(&mut self) -> Vec<InputEvent> {
        let mut out = Vec::new();
        self.release_all(&mut out);
        out
    }
}

/// Reason a command lease was denied or revoked by Maelstrom's supervisory boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseYieldReason {
    SupervisorPaused,
    SafetyVetoed,
}

/// Zero-size compile-time proof that `DispatchSupervisor` and `SafetyVetoFilter` approved
/// input emission on this tick and any stale latches were validated.
/// Cannot be constructed outside `MaelstromLease::acquire`.
#[derive(Debug, Clone, Copy)]
pub struct MaelstromPermit {
    _private: (),
}

/// Stateless input emitter gated by `&MaelstromPermit` so kernels enforce supervisory invariants
/// via Rust's type system without holding mutable borrows across `&mut self` transitions.
pub struct CommandSink;

impl CommandSink {
    pub fn tap_key(_permit: &MaelstromPermit, events: &mut Vec<InputEvent>, key_code: u32) {
        events.push(InputEvent::KeyDown { key_code });
        events.push(InputEvent::KeyUp { key_code });
    }

    pub fn click_at(_permit: &MaelstromPermit, events: &mut Vec<InputEvent>, x: i32, y: i32) {
        events.push(InputEvent::MouseMove { x, y });
        events.push(InputEvent::MouseDown { button: 1 });
        events.push(InputEvent::MouseUp { button: 1 });
    }

    pub fn set_exclusive_held_key(
        _permit: &MaelstromPermit,
        latches: &mut InputLatchTracker,
        events: &mut Vec<InputEvent>,
        key_code: Option<u32>,
    ) -> bool {
        latches.set_exclusive_held_key(key_code, events)
    }

    pub fn release_all(
        _permit: &MaelstromPermit,
        latches: &mut InputLatchTracker,
        events: &mut Vec<InputEvent>,
    ) {
        latches.release_all(events);
    }
}

/// Guard issuing a `MaelstromPermit` only when safety & supervisory preconditions hold.
pub struct MaelstromLease;

impl MaelstromLease {
    pub fn acquire(
        supervisor: &DispatchSupervisor,
        verified: bool,
        human_mouse_moved: bool,
        safety_veto: Option<&mut SafetyVetoFilter>,
        prompt_text: Option<&str>,
        latches: &mut InputLatchTracker,
        events: &mut Vec<InputEvent>,
    ) -> Result<MaelstromPermit, LeaseYieldReason> {
        if let Some(veto) = safety_veto {
            if let SafetyVetoOutcome::Vetoed { dismiss_events, .. } =
                veto.evaluate_prompt(prompt_text)
            {
                latches.release_all(events);
                events.extend(dismiss_events);
                return Err(LeaseYieldReason::SafetyVetoed);
            }
        }
        if !supervisor.may_dispatch(verified, human_mouse_moved) {
            latches.release_all(events);
            return Err(LeaseYieldReason::SupervisorPaused);
        }
        Ok(MaelstromPermit { _private: () })
    }
}

// ---------------------------------------------------------------------------
// 2. Reusable Mechanical Kernels
// ---------------------------------------------------------------------------

/// Outcome of stepping `CueSequenceKernel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueStepOutcome {
    Dispatched {
        key_code: u32,
        index: usize,
        sequence_completed: bool,
    },
    WaitingInterval,
    EmptyQueue,
}

/// Plays a timed sequence of key-code cues cleanly via `CommandSink`.
/// Shared by directional rhythm games, prompt chains, and duel cue responses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CueSequenceKernel {
    pub queue: Vec<u32>,
    pub cursor: usize,
    pub interval_ms: f64,
    pub last_action_ms: f64,
}

impl CueSequenceKernel {
    pub fn new(interval_ms: f64) -> Self {
        Self {
            queue: Vec::new(),
            cursor: 0,
            interval_ms: interval_ms.max(0.0),
            last_action_ms: 0.0,
        }
    }

    pub fn load(&mut self, keys: Vec<u32>) {
        self.queue = keys;
        self.cursor = 0;
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.cursor = 0;
    }

    pub fn step(
        &mut self,
        permit: &MaelstromPermit,
        now_ms: f64,
        events: &mut Vec<InputEvent>,
    ) -> CueStepOutcome {
        if self.queue.is_empty() || self.cursor >= self.queue.len() {
            return CueStepOutcome::EmptyQueue;
        }
        if (now_ms - self.last_action_ms) < self.interval_ms {
            return CueStepOutcome::WaitingInterval;
        }
        let idx = self.cursor;
        let key_code = self.queue[idx];
        CommandSink::tap_key(permit, events, key_code);
        self.last_action_ms = now_ms;
        self.cursor += 1;
        CueStepOutcome::Dispatched {
            key_code,
            index: idx,
            sequence_completed: self.cursor >= self.queue.len(),
        }
    }
}

/// Normalized target or hazard moving along a 1D/2D capture lane.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LaneEntity {
    pub x: f64,
    pub y: f64,
    pub is_hazard: bool,
    pub priority: f64,
}

/// Lateral steering directive computed by `evaluate_lane_intercept`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterceptDirective {
    MoveNegative,
    MovePositive,
    Hold,
}

/// Parameters governing lateral target-intercept & hazard avoidance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LaneInterceptConfig {
    pub left_vk: u32,
    pub right_vk: u32,
    pub half_width: f64,
    pub hazard_y_min: f64,
    pub hazard_y_max: f64,
    pub hazard_margin: f64,
    pub step_delta_x: f64,
}

impl Default for LaneInterceptConfig {
    fn default() -> Self {
        Self {
            left_vk: 0x41,  // 'A'
            right_vk: 0x44, // 'D'
            half_width: 0.08,
            hazard_y_min: 0.65,
            hazard_y_max: 1.05,
            hazard_margin: 0.05,
            step_delta_x: 0.02,
        }
    }
}

/// Pure lane-intercept solver: dodges imminent hazards first, then pursues lowest high-priority target.
pub fn evaluate_lane_intercept(
    agent_x: f64,
    entities: &[LaneEntity],
    cfg: &LaneInterceptConfig,
) -> InterceptDirective {
    if entities.is_empty() {
        return InterceptDirective::Hold;
    }

    if let Some(hazard) = entities.iter().find(|e| {
        e.is_hazard
            && e.y >= cfg.hazard_y_min
            && e.y <= cfg.hazard_y_max
            && (e.x - agent_x).abs() < (cfg.half_width + cfg.hazard_margin)
    }) {
        return if hazard.x > agent_x {
            InterceptDirective::MoveNegative
        } else {
            InterceptDirective::MovePositive
        };
    }

    let mut targets: Vec<&LaneEntity> = entities
        .iter()
        .filter(|e| !e.is_hazard && e.y <= 1.0 && e.priority > 0.0)
        .collect();
    if targets.is_empty() {
        return InterceptDirective::Hold;
    }

    targets.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap_or(core::cmp::Ordering::Equal));
    let dx = targets[0].x - agent_x;
    if dx.abs() <= (cfg.half_width * 0.5) {
        InterceptDirective::Hold
    } else if dx < 0.0 {
        InterceptDirective::MoveNegative
    } else {
        InterceptDirective::MovePositive
    }
}

/// Drives lateral lane interception with automatic held-key latch switching & release.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterceptLaneKernel {
    pub config: LaneInterceptConfig,
    pub agent_x: f64,
}

impl InterceptLaneKernel {
    pub fn new(config: LaneInterceptConfig) -> Self {
        Self {
            config,
            agent_x: 0.5,
        }
    }

    pub fn step(
        &mut self,
        permit: &MaelstromPermit,
        entities: &[LaneEntity],
        latches: &mut InputLatchTracker,
        events: &mut Vec<InputEvent>,
    ) -> (InterceptDirective, bool) {
        let dir = evaluate_lane_intercept(self.agent_x, entities, &self.config);
        let changed = match dir {
            InterceptDirective::MoveNegative => {
                let c = CommandSink::set_exclusive_held_key(
                    permit,
                    latches,
                    events,
                    Some(self.config.left_vk),
                );
                self.agent_x = (self.agent_x - self.config.step_delta_x).max(0.0);
                c
            }
            InterceptDirective::MovePositive => {
                let c = CommandSink::set_exclusive_held_key(
                    permit,
                    latches,
                    events,
                    Some(self.config.right_vk),
                );
                self.agent_x = (self.agent_x + self.config.step_delta_x).min(1.0);
                c
            }
            InterceptDirective::Hold => {
                CommandSink::set_exclusive_held_key(permit, latches, events, None)
            }
        };
        (dir, changed)
    }
}

// ---------------------------------------------------------------------------
// 3. Generic 4-Port Grid Circuit & Pathfinding Kernel
// ---------------------------------------------------------------------------

pub const PORT_NORTH: u8 = 1 << 0;
pub const PORT_EAST: u8 = 1 << 1;
pub const PORT_SOUTH: u8 = 1 << 2;
pub const PORT_WEST: u8 = 1 << 3;

#[inline]
pub fn rotate_ports_cw(ports: u8, rotations: u8) -> u8 {
    let mut p = ports & 0x0F;
    let r = rotations % 4;
    for _ in 0..r {
        p = ((p << 1) & 0x0F) | ((p >> 3) & 0x01);
    }
    p
}

/// Evaluates whether a connected cardinal 4-port path links `source` to `sink`.
pub fn is_port_circuit_complete<F>(
    rows: usize,
    cols: usize,
    source: (usize, usize),
    sink: (usize, usize),
    active_ports_at: F,
) -> bool
where
    F: Fn(usize, usize) -> u8,
{
    if rows == 0
        || cols == 0
        || source.0 >= rows
        || source.1 >= cols
        || sink.0 >= rows
        || sink.1 >= cols
    {
        return false;
    }

    let mut visited = vec![vec![false; cols]; rows];
    let mut queue = VecDeque::new();
    queue.push_back(source);
    visited[source.0][source.1] = true;

    while let Some((r, c)) = queue.pop_front() {
        if (r, c) == sink {
            return true;
        }
        let cur = active_ports_at(r, c);
        let neighbors = [
            ((r.wrapping_sub(1), c), PORT_NORTH, PORT_SOUTH),
            ((r, c + 1), PORT_EAST, PORT_WEST),
            ((r + 1, c), PORT_SOUTH, PORT_NORTH),
            ((r, c.wrapping_sub(1)), PORT_WEST, PORT_EAST),
        ];
        for &((nr, nc), my_port, rev_port) in &neighbors {
            if nr < rows && nc < cols && !visited[nr][nc] && (cur & my_port) != 0 {
                if (active_ports_at(nr, nc) & rev_port) != 0 {
                    visited[nr][nc] = true;
                    queue.push_back((nr, nc));
                }
            }
        }
    }
    false
}

/// Computes minimal clockwise clicks `((row, col), clicks)` needed to complete a 4-port grid circuit.
pub fn solve_port_circuit<Walkable, BasePorts, CurRot, Fixed>(
    rows: usize,
    cols: usize,
    source: (usize, usize),
    sink: (usize, usize),
    is_walkable: Walkable,
    base_ports_at: BasePorts,
    current_rotation_at: CurRot,
    is_fixed_at: Fixed,
) -> Option<Vec<((usize, usize), u8)>>
where
    Walkable: Fn(usize, usize) -> bool,
    BasePorts: Fn(usize, usize) -> u8,
    CurRot: Fn(usize, usize) -> u8,
    Fixed: Fn(usize, usize) -> bool,
{
    if is_port_circuit_complete(rows, cols, source, sink, |r, c| {
        rotate_ports_cw(base_ports_at(r, c), current_rotation_at(r, c))
    }) {
        return Some(Vec::new());
    }
    if source.0 >= rows || source.1 >= cols || sink.0 >= rows || sink.1 >= cols {
        return None;
    }

    let mut visited = vec![vec![false; cols]; rows];
    let mut queue = VecDeque::new();
    queue.push_back((source, vec![source]));
    visited[source.0][source.1] = true;

    let mut found_path = None;
    while let Some(((r, c), path)) = queue.pop_front() {
        if (r, c) == sink {
            found_path = Some(path);
            break;
        }
        for (dr, dc) in [(-1isize, 0isize), (0, 1), (1, 0), (0, -1)] {
            let nr = r as isize + dr;
            let nc = c as isize + dc;
            if nr >= 0 && nr < rows as isize && nc >= 0 && nc < cols as isize {
                let (unr, unc) = (nr as usize, nc as usize);
                if !visited[unr][unc] && is_walkable(unr, unc) {
                    visited[unr][unc] = true;
                    let mut next = path.clone();
                    next.push((unr, unc));
                    queue.push_back(((unr, unc), next));
                }
            }
        }
    }

    let path = found_path?;
    let mut solution = Vec::new();
    for i in 0..path.len() {
        let (r, c) = path[i];
        if is_fixed_at(r, c) {
            continue;
        }
        let mut required = 0u8;
        if i > 0 {
            let (pr, pc) = path[i - 1];
            required |= if pr < r {
                PORT_NORTH
            } else if pr > r {
                PORT_SOUTH
            } else if pc < c {
                PORT_WEST
            } else {
                PORT_EAST
            };
        }
        if i + 1 < path.len() {
            let (nr, nc) = path[i + 1];
            required |= if nr < r {
                PORT_NORTH
            } else if nr > r {
                PORT_SOUTH
            } else if nc < c {
                PORT_WEST
            } else {
                PORT_EAST
            };
        }

        let cur_rot = current_rotation_at(r, c);
        let base = base_ports_at(r, c);
        let best = (0..4)
            .filter_map(|rot| {
                let ports = rotate_ports_cw(base, rot);
                if (ports & required) == required {
                    Some((rot + 4 - cur_rot) % 4)
                } else {
                    None
                }
            })
            .min()?;
        if best > 0 {
            solution.push(((r, c), best));
        }
    }
    Some(solution)
}

// ---------------------------------------------------------------------------
// 4. Threshold & Retry/Cooldown Policies
// ---------------------------------------------------------------------------

/// Reusable failure-cap and TTL lockout policy shared across activities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CooldownPolicyState {
    pub max_consecutive_failures: u32,
    pub consecutive_failures: u32,
    pub cooldown_ms: f64,
    pub locked_until_ms: f64,
}

impl CooldownPolicyState {
    pub fn new(max_consecutive_failures: u32, cooldown_ms: f64) -> Self {
        Self {
            max_consecutive_failures,
            consecutive_failures: 0,
            cooldown_ms,
            locked_until_ms: 0.0,
        }
    }

    pub fn can_attempt(&self, now_ms: f64) -> bool {
        now_ms >= self.locked_until_ms && self.consecutive_failures < self.max_consecutive_failures
    }

    pub fn record_failure(&mut self, now_ms: f64) -> bool {
        self.consecutive_failures += 1;
        if self.consecutive_failures >= self.max_consecutive_failures {
            self.locked_until_ms = now_ms + self.cooldown_ms;
            true
        } else {
            false
        }
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.locked_until_ms = 0.0;
    }

    pub fn refresh_lock(&mut self, now_ms: f64) -> f64 {
        let rem = (self.locked_until_ms - now_ms).max(0.0);
        if rem <= 0.0 && self.consecutive_failures >= self.max_consecutive_failures {
            self.consecutive_failures = 0;
        }
        rem
    }
}

/// Evaluates an inclusive goal threshold (`current >= target`) for zero-waste early exit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ThresholdOutcome {
    Reached { progress_ratio: f64 },
    Continue { progress_ratio: f64 },
}

pub fn evaluate_threshold_goal(current: u32, target: u32) -> ThresholdOutcome {
    if current >= target {
        ThresholdOutcome::Reached {
            progress_ratio: 1.0,
        }
    } else {
        ThresholdOutcome::Continue {
            progress_ratio: (current as f64) / (target as f64),
        }
    }
}

// ---------------------------------------------------------------------------
// 5. Declarative Instruction Set, ActivitySpec, and GamePack Contract
// ---------------------------------------------------------------------------

/// High-level mechanical kernel kind powering a registered game activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActivityKernelKind {
    CueSequence,
    InterceptLane,
    GridCircuit,
    TimedResourceCycle,
    UtilityCardCombat,
}

/// Algebraic micro-instructions executed by Maelstrom kernels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MaelstromOp {
    TapKey { vk: u32 },
    HoldKey { vk: u32 },
    ReleaseHeld,
    ClickNorm { u: f32, v: f32 },
    Complete,
    YieldPause,
}

/// Algebraic button/key action executed at `ActivityWrapper` lifecycle transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WrapperAction {
    None,
    TapKey(u32),
    ClickAt(i32, i32),
}

impl WrapperAction {
    pub fn emit(&self, permit: &MaelstromPermit, events: &mut Vec<InputEvent>) -> bool {
        match *self {
            WrapperAction::None => false,
            WrapperAction::TapKey(vk) => {
                CommandSink::tap_key(permit, events, vk);
                true
            }
            WrapperAction::ClickAt(x, y) => {
                CommandSink::click_at(permit, events, x, y);
                true
            }
        }
    }
}

/// Pure data wrapper configuration: defines only WHICH buttons/timings differ per mini-game/activity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrapperConfig {
    pub min_resource_cost: u32,
    pub action_interval_ms: f64,
    pub timeout_ms: Option<f64>,
    pub enter: WrapperAction,
    pub select: WrapperAction,
    pub early_exit: WrapperAction,
    pub dismiss: WrapperAction,
}

impl Default for WrapperConfig {
    fn default() -> Self {
        Self {
            min_resource_cost: 0,
            action_interval_ms: 120.0,
            timeout_ms: None,
            enter: WrapperAction::TapKey(0x58), // VK_X
            select: WrapperAction::None,
            early_exit: WrapperAction::None,
            dismiss: WrapperAction::TapKey(0x20), // VK_SPACE
        }
    }
}

/// Normalized host/UI signals consumed by `ActivityWrapper` on each tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WrapperSignals<'a> {
    pub now_ms: f64,
    pub available_resource: u32,
    pub menu_visible: bool,
    pub active_visible: bool,
    pub summary_visible: bool,
    pub prompt_text: Option<&'a str>,
}

/// Shared lifecycle state owned by Maelstrom for every wrapped game/activity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum WrapperPhase {
    Idle,
    Entering,
    Selecting,
    Active,
    Exiting,
    Dismissing,
    Completed,
    Failed,
    ResourceExhausted,
    CooldownLocked { remaining_ms: f64 },
    Paused,
}

/// Control returned by an inner activity kernel step inside `ActivityWrapper::step_with`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveKernelControl {
    Continue { submitted: bool },
    ExitEarly,
    Completed,
}

/// Uniform step output produced by `ActivityWrapper`.
#[derive(Debug, Clone, PartialEq)]
pub struct WrapperStepResult {
    pub phase: WrapperPhase,
    pub events: Vec<InputEvent>,
    pub action_submitted: bool,
    pub time_remaining_ms: Option<f64>,
}

/// Universal session wrapper owning Enter -> Select -> Kernel -> Exit -> Dismiss,
/// interval throttling, timeout watchdog, retry/cooldown policy, safety veto, and RAII latches.
/// Adding features here upgrades every wrapped mini-game/activity automatically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityWrapper {
    pub config: WrapperConfig,
    pub phase: WrapperPhase,
    pub cooldown: CooldownPolicyState,
    pub latches: InputLatchTracker,
    #[serde(skip)]
    pub safety_veto: SafetyVetoFilter,
    pub session_start_ms: f64,
    pub last_action_ms: f64,
    pub runs_completed: u32,
    pub runs_failed: u32,
}

impl ActivityWrapper {
    pub fn new(config: WrapperConfig, cooldown: CooldownPolicyState) -> Self {
        Self {
            config,
            phase: WrapperPhase::Idle,
            cooldown,
            latches: InputLatchTracker::new(),
            safety_veto: SafetyVetoFilter::default(),
            session_start_ms: 0.0,
            last_action_ms: 0.0,
            runs_completed: 0,
            runs_failed: 0,
        }
    }

    pub fn from_spec(spec: &ActivitySpec) -> Self {
        Self::new(
            spec.wrapper.clone(),
            CooldownPolicyState::new(spec.max_consecutive_failures, spec.cooldown_ms),
        )
    }

    pub fn can_start(&self, now_ms: f64, available_resource: u32) -> bool {
        self.cooldown.can_attempt(now_ms) && available_resource >= self.config.min_resource_cost
    }

    pub fn start(&mut self, now_ms: f64, available_resource: u32) -> Result<(), &'static str> {
        if !self.cooldown.can_attempt(now_ms) {
            let remaining = self.cooldown.refresh_lock(now_ms);
            self.phase = WrapperPhase::CooldownLocked {
                remaining_ms: remaining,
            };
            return Err("Activity cooldown lockout active or retry cap exhausted");
        }
        if available_resource < self.config.min_resource_cost {
            self.phase = WrapperPhase::ResourceExhausted;
            return Err("Insufficient resource to start activity");
        }
        self.latches = InputLatchTracker::new();
        self.session_start_ms = now_ms;
        self.last_action_ms = 0.0;
        self.phase = if self.config.enter != WrapperAction::None {
            WrapperPhase::Entering
        } else if self.config.select != WrapperAction::None {
            WrapperPhase::Selecting
        } else {
            WrapperPhase::Active
        };
        Ok(())
    }

    pub fn stop(&mut self) -> Vec<InputEvent> {
        self.phase = WrapperPhase::Idle;
        self.latches.release_all_vec()
    }

    pub fn step_with<F>(
        &mut self,
        signals: &WrapperSignals<'_>,
        supervisor: &DispatchSupervisor,
        verified: bool,
        mut run_kernel: F,
    ) -> WrapperStepResult
    where
        F: FnMut(
            &MaelstromPermit,
            &mut InputLatchTracker,
            &mut Vec<InputEvent>,
        ) -> ActiveKernelControl,
    {
        let mut events = Vec::new();
        let mut action_submitted = false;
        let now_ms = signals.now_ms;

        // 1. Acquire capability permit (enforces SafetyVeto + DispatchSupervisor + latch release)
        let Ok(permit) = MaelstromLease::acquire(
            supervisor,
            verified,
            false,
            Some(&mut self.safety_veto),
            signals.prompt_text,
            &mut self.latches,
            &mut events,
        ) else {
            if !matches!(
                self.phase,
                WrapperPhase::Idle
                    | WrapperPhase::Completed
                    | WrapperPhase::Failed
                    | WrapperPhase::ResourceExhausted
                    | WrapperPhase::CooldownLocked { .. }
            ) {
                self.phase = WrapperPhase::Paused;
            }
            return WrapperStepResult {
                phase: self.phase,
                events,
                action_submitted: false,
                time_remaining_ms: self
                    .config
                    .timeout_ms
                    .map(|t| (t - (now_ms - self.session_start_ms)).max(0.0)),
            };
        };

        // 2. Resume cleanly from Paused based on observed screen state
        if self.phase == WrapperPhase::Paused {
            self.phase = if signals.summary_visible {
                WrapperPhase::Dismissing
            } else if signals.active_visible {
                WrapperPhase::Active
            } else if signals.menu_visible && self.config.select != WrapperAction::None {
                WrapperPhase::Selecting
            } else if self.config.enter != WrapperAction::None {
                WrapperPhase::Entering
            } else {
                WrapperPhase::Active
            };
        }

        // 3. Enforce optional session timeout watchdog
        let in_running_phase = matches!(
            self.phase,
            WrapperPhase::Entering
                | WrapperPhase::Selecting
                | WrapperPhase::Active
                | WrapperPhase::Exiting
                | WrapperPhase::Dismissing
        );
        if in_running_phase {
            if let Some(limit_ms) = self.config.timeout_ms {
                if (now_ms - self.session_start_ms) > limit_ms {
                    CommandSink::release_all(&permit, &mut self.latches, &mut events);
                    self.runs_failed += 1;
                    if self.cooldown.record_failure(now_ms) {
                        let rem = self.cooldown.refresh_lock(now_ms);
                        self.phase = WrapperPhase::CooldownLocked { remaining_ms: rem };
                    } else {
                        self.phase = WrapperPhase::Failed;
                    }
                    return WrapperStepResult {
                        phase: self.phase,
                        events,
                        action_submitted: false,
                        time_remaining_ms: Some(0.0),
                    };
                }
            }
        }

        // 4. Shared Wrapper State Transitions
        if self.phase == WrapperPhase::Entering {
            if signals.available_resource < self.config.min_resource_cost {
                self.phase = WrapperPhase::ResourceExhausted;
            } else if signals.summary_visible {
                self.phase = WrapperPhase::Dismissing;
            } else if signals.active_visible {
                self.phase = WrapperPhase::Active;
            } else if signals.menu_visible {
                self.phase = if self.config.select != WrapperAction::None {
                    WrapperPhase::Selecting
                } else {
                    WrapperPhase::Active
                };
            } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                && self.config.enter.emit(&permit, &mut events)
            {
                action_submitted = true;
                self.last_action_ms = now_ms;
            }
        }

        if self.phase == WrapperPhase::Selecting {
            if signals.summary_visible {
                self.phase = WrapperPhase::Dismissing;
            } else if signals.active_visible {
                self.phase = WrapperPhase::Active;
            } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                && self.config.select.emit(&permit, &mut events)
            {
                action_submitted = true;
                self.last_action_ms = now_ms;
            }
        }

        match self.phase {
            WrapperPhase::Idle
            | WrapperPhase::Completed
            | WrapperPhase::Failed
            | WrapperPhase::ResourceExhausted
            | WrapperPhase::Paused
            | WrapperPhase::Entering
            | WrapperPhase::Selecting => {}
            WrapperPhase::CooldownLocked { .. } => {
                let rem = self.cooldown.refresh_lock(now_ms);
                self.phase = if rem <= 0.0 {
                    WrapperPhase::Idle
                } else {
                    WrapperPhase::CooldownLocked { remaining_ms: rem }
                };
            }
            WrapperPhase::Active => {
                if signals.summary_visible {
                    CommandSink::release_all(&permit, &mut self.latches, &mut events);
                    self.phase = WrapperPhase::Dismissing;
                } else {
                    match run_kernel(&permit, &mut self.latches, &mut events) {
                        ActiveKernelControl::Continue { submitted } => {
                            action_submitted = submitted;
                        }
                        ActiveKernelControl::ExitEarly => {
                            CommandSink::release_all(&permit, &mut self.latches, &mut events);
                            self.phase = if self.config.early_exit != WrapperAction::None {
                                WrapperPhase::Exiting
                            } else {
                                WrapperPhase::Dismissing
                            };
                        }
                        ActiveKernelControl::Completed => {
                            CommandSink::release_all(&permit, &mut self.latches, &mut events);
                            self.phase = WrapperPhase::Dismissing;
                        }
                    }
                }
            }
            WrapperPhase::Exiting => {
                if signals.summary_visible {
                    self.phase = WrapperPhase::Dismissing;
                } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                    && self.config.early_exit.emit(&permit, &mut events)
                {
                    action_submitted = true;
                    self.last_action_ms = now_ms;
                }
            }
            WrapperPhase::Dismissing => {
                if !signals.summary_visible && !signals.active_visible {
                    self.runs_completed += 1;
                    self.cooldown.record_success();
                    self.phase = WrapperPhase::Completed;
                } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                    && self.config.dismiss.emit(&permit, &mut events)
                {
                    action_submitted = true;
                    self.last_action_ms = now_ms;
                }
            }
        }

        WrapperStepResult {
            phase: self.phase,
            events,
            action_submitted,
            time_remaining_ms: self
                .config
                .timeout_ms
                .map(|t| (t - (now_ms - self.session_start_ms)).max(0.0)),
        }
    }
}

/// Pure data descriptor turning a game-specific avenue into a Maelstrom configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivitySpec {
    pub id: String,
    pub display_name: String,
    pub kernel: ActivityKernelKind,
    pub min_resource_cost: u32,
    pub interact_vk: u32,
    pub dismiss_vk: u32,
    pub action_interval_ms: f64,
    pub max_consecutive_failures: u32,
    pub cooldown_ms: f64,
    pub wrapper: WrapperConfig,
}

impl ActivitySpec {
    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        kernel: ActivityKernelKind,
    ) -> Self {
        Self {
            id: id.into(),
            display_name: display_name.into(),
            kernel,
            min_resource_cost: 0,
            interact_vk: 0x58, // VK_X
            dismiss_vk: 0x20,  // VK_SPACE
            action_interval_ms: 120.0,
            max_consecutive_failures: 3,
            cooldown_ms: 300_000.0,
            wrapper: WrapperConfig::default(),
        }
    }

    pub fn with_resource_cost(mut self, cost: u32) -> Self {
        self.min_resource_cost = cost;
        self.wrapper.min_resource_cost = cost;
        self
    }

    pub fn with_interval_ms(mut self, interval_ms: f64) -> Self {
        self.action_interval_ms = interval_ms;
        self.wrapper.action_interval_ms = interval_ms;
        self
    }

    pub fn with_failure_policy(mut self, max_failures: u32, cooldown_ms: f64) -> Self {
        self.max_consecutive_failures = max_failures;
        self.cooldown_ms = cooldown_ms;
        self
    }

    pub fn with_wrapper(mut self, wrapper: WrapperConfig) -> Self {
        self.min_resource_cost = wrapper.min_resource_cost;
        self.action_interval_ms = wrapper.action_interval_ms;
        if let WrapperAction::TapKey(vk) = wrapper.enter {
            self.interact_vk = vk;
        }
        if let WrapperAction::TapKey(vk) = wrapper.dismiss {
            self.dismiss_vk = vk;
        }
        self.wrapper = wrapper;
        self
    }
}

/// Trait implemented by any game pack (e.g., Wizard101) to run on the shared Maelstrom VM.
pub trait GamePack {
    fn pack_id(&self) -> &'static str;
    fn activities(&self) -> &[ActivitySpec];

    fn find_activity(&self, id: &str) -> Option<&ActivitySpec> {
        self.activities().iter().find(|spec| spec.id == id)
    }
}

// ---------------------------------------------------------------------------
// 5. Shared Normalized Intro/Outro Layout & Sigil->Select->Play->Game->Rewards Loop
// ---------------------------------------------------------------------------

/// Shared UI layout expressed in resolution-invariant normalized coordinates `[0.0, 1.0]`.
/// Mini-games plug between identical intro (`Select` + `Play`) and outro (`Rewards` / `PlayAgain` / `Exit`)
/// buttons, reusing the same normalized geometry instead of hardcoding pixels per mini-game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedUiLayout {
    pub layout_id: String,
    pub sigil_key: u32,
    pub select_button: NormalizedPoint,
    pub play_button: NormalizedPoint,
    pub early_exit_button: NormalizedPoint,
    pub rewards_close_button: NormalizedPoint,
    pub play_again_button: NormalizedPoint,
}

impl SharedUiLayout {
    /// Canonical Wizard101 Fairgrounds mini-game layout (shared selector/play/close/rewards positions).
    pub fn w101_fairgrounds(select_tile: NormalizedPoint) -> Self {
        Self {
            layout_id: "w101.fairgrounds.shared".to_string(),
            sigil_key: 0x58, // VK_X
            select_button: select_tile,
            play_button: NormalizedPoint::new_clamped(0.50, 0.78),
            early_exit_button: NormalizedPoint::new_clamped(0.94, 0.08),
            rewards_close_button: NormalizedPoint::new_clamped(0.50, 0.80),
            play_again_button: NormalizedPoint::new_clamped(0.38, 0.80),
        }
    }

    /// Canonical Wizard101 Pet Pavilion kiosk layout (Dance, Gobbler Drop, Maze, Cannon).
    pub fn w101_pet_pavilion(select_tile: NormalizedPoint) -> Self {
        Self {
            layout_id: "w101.pet_pavilion.shared".to_string(),
            sigil_key: 0x58, // VK_X
            select_button: select_tile,
            play_button: NormalizedPoint::new_clamped(0.50, 0.76),
            early_exit_button: NormalizedPoint::new_clamped(0.40, 0.67),
            rewards_close_button: NormalizedPoint::new_clamped(0.50, 0.78),
            play_again_button: NormalizedPoint::new_clamped(0.36, 0.78),
        }
    }

    pub fn pixel_for(
        &self,
        point: NormalizedPoint,
        viewport_w: u32,
        viewport_h: u32,
    ) -> (i32, i32) {
        let (x, y) = point.to_pixel(viewport_w.max(1), viewport_h.max(1));
        (x as i32, y as i32)
    }

    pub fn wrapper_action_click(
        point: NormalizedPoint,
        viewport_w: u32,
        viewport_h: u32,
    ) -> WrapperAction {
        let (x, y) = point.to_pixel(viewport_w.max(1), viewport_h.max(1));
        WrapperAction::ClickAt(x as i32, y as i32)
    }
}

/// Exact canonical activity/minigame cycle states requested across Maelstrom runs:
/// `Idle -> Sigil -> Select -> Play -> GamePart -> Rewards -> RepeatOrReturnToIdle -> Completed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrapperCyclePhase {
    Idle,
    Sigil,
    Select,
    Play,
    GamePart,
    Rewards,
    RepeatOrReturnToIdle,
    ReturningToIdle,
    Completed,
    Recovering,
    Paused,
    Failed,
}

/// Screen/loop signals for the unified `Sigil -> Select -> Play -> GamePart -> Rewards -> RepeatOrReturnToIdle` loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WrapperCycleSignals<'a> {
    pub now_ms: f64,
    pub available_resource: u32,
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub sigil_prompt_visible: bool,
    pub selector_visible: bool,
    pub play_page_visible: bool,
    pub game_board_visible: bool,
    pub rewards_visible: bool,
    pub native_idle_verified: bool,
    pub prompt_text: Option<&'a str>,
}

/// Result of one step on the unified mini-game/activity loop.
#[derive(Debug, Clone, PartialEq)]
pub struct WrapperCycleOutcome {
    pub cycle_phase: WrapperCyclePhase,
    pub rounds_completed: u32,
    pub target_rounds: u32,
    pub events: Vec<InputEvent>,
    pub action_submitted: bool,
    pub recovery_phase: RecoveryPhase,
}

// ---------------------------------------------------------------------------
// 6. Mandatory Always-Active Recovery & Non-Idle Panic-Stop Prevention
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryPhase {
    IdleVerified,
    ActiveRunArmed,
    DrainingNonIdle,
    QuietVerification,
    Quarantined,
}

/// Recovery system attached to EVERY Maelstrom run by default.
/// Prevents panic-stops while in a non-idle state: any stop, fault, or drop
/// from a non-idle phase releases held inputs and drains cleanly into verified Idle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecoveryMonitor {
    pub phase: RecoveryPhase,
    pub active_since_ms: Option<f64>,
    pub quiet_since_ms: Option<f64>,
    pub required_quiet_ms: f64,
    pub drain_reason: Option<String>,
    pub safe_stops_completed: u64,
    pub quarantine_events: u64,
}

impl Default for RecoveryMonitor {
    fn default() -> Self {
        Self::new(1000.0)
    }
}

impl RecoveryMonitor {
    pub fn new(required_quiet_ms: f64) -> Self {
        Self {
            phase: RecoveryPhase::IdleVerified,
            active_since_ms: None,
            quiet_since_ms: None,
            required_quiet_ms: required_quiet_ms.max(100.0),
            drain_reason: None,
            safe_stops_completed: 0,
            quarantine_events: 0,
        }
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, RecoveryPhase::IdleVerified)
    }

    pub fn is_idle_verified(&self) -> bool {
        self.phase == RecoveryPhase::IdleVerified
    }

    pub fn arm_run(&mut self, now_ms: f64) {
        if !matches!(
            self.phase,
            RecoveryPhase::Quarantined
                | RecoveryPhase::DrainingNonIdle
                | RecoveryPhase::QuietVerification
        ) {
            self.phase = RecoveryPhase::ActiveRunArmed;
            self.active_since_ms = Some(now_ms);
            self.drain_reason = None;
        }
    }

    /// Transitions a non-idle run safely into draining/quiet-verification rather than
    /// aborting or dropping with held keys.
    pub fn request_safe_stop(
        &mut self,
        reason: impl Into<String>,
        latches: &mut InputLatchTracker,
        events: &mut Vec<InputEvent>,
    ) {
        latches.release_all(events);
        if self.phase == RecoveryPhase::IdleVerified {
            return;
        }
        self.drain_reason = Some(reason.into());
        self.quiet_since_ms = None;
        self.phase = RecoveryPhase::DrainingNonIdle;
    }

    /// Quarantines a run only if input cleanup or window verification failed fatally.
    pub fn quarantine(
        &mut self,
        reason: impl Into<String>,
        latches: &mut InputLatchTracker,
        events: &mut Vec<InputEvent>,
    ) {
        latches.release_all(events);
        self.drain_reason = Some(reason.into());
        self.phase = RecoveryPhase::Quarantined;
        self.quarantine_events += 1;
    }

    /// Advances safe drain -> quiet verification -> `IdleVerified`.
    /// Never admits a return to `IdleVerified` while latches remain dirty or scene isn't quiet/idle.
    pub fn step_recovery(
        &mut self,
        now_ms: f64,
        latches: &mut InputLatchTracker,
        native_idle: bool,
        human_input_quiet: bool,
        events: &mut Vec<InputEvent>,
    ) -> RecoveryPhase {
        if matches!(
            self.phase,
            RecoveryPhase::DrainingNonIdle | RecoveryPhase::QuietVerification
        ) {
            if !latches.is_clean() {
                latches.release_all(events);
            }
            if !latches.is_clean() || !native_idle || !human_input_quiet {
                self.quiet_since_ms = None;
                self.phase = RecoveryPhase::DrainingNonIdle;
                return self.phase;
            }
            match self.quiet_since_ms {
                None => {
                    self.quiet_since_ms = Some(now_ms);
                    self.phase = RecoveryPhase::QuietVerification;
                }
                Some(since) if (now_ms - since) >= self.required_quiet_ms => {
                    self.phase = RecoveryPhase::IdleVerified;
                    self.active_since_ms = None;
                    self.quiet_since_ms = None;
                    self.drain_reason = None;
                    self.safe_stops_completed += 1;
                }
                Some(_) => {
                    self.phase = RecoveryPhase::QuietVerification;
                }
            }
        }
        self.phase
    }

    /// Clears a quarantine only after verified cleanup + quiet settle.
    pub fn acknowledge_recovery(
        &mut self,
        cleanup_verified: bool,
        latches: &InputLatchTracker,
    ) -> Result<(), &'static str> {
        if !cleanup_verified || !latches.is_clean() {
            return Err("Cannot clear recovery while latches or cleanup remain unverified");
        }
        self.phase = RecoveryPhase::IdleVerified;
        self.drain_reason = None;
        self.quiet_since_ms = None;
        Ok(())
    }
}

/// RAII non-idle stop guard: guarantees that dropping an in-flight scope while
/// non-idle NEVER performs an uncleaned panic-stop; all latches release and `RecoveryMonitor`
/// enters `DrainingNonIdle` automatically without unwinding.
pub struct NonIdleStopGuard<'a> {
    monitor: &'a mut RecoveryMonitor,
    latches: &'a mut InputLatchTracker,
    release_log: &'a mut Vec<InputEvent>,
    disarmed: bool,
}

impl<'a> NonIdleStopGuard<'a> {
    pub fn enter(
        now_ms: f64,
        monitor: &'a mut RecoveryMonitor,
        latches: &'a mut InputLatchTracker,
        release_log: &'a mut Vec<InputEvent>,
    ) -> Self {
        monitor.arm_run(now_ms);
        Self {
            monitor,
            latches,
            release_log,
            disarmed: false,
        }
    }

    /// Explicitly marks the run cleanly idle after verification so Drop does not trigger drain.
    pub fn mark_clean_idle(mut self, now_ms: f64, native_idle: bool) -> RecoveryPhase {
        let phase =
            self.monitor
                .step_recovery(now_ms, self.latches, native_idle, true, self.release_log);
        if self.latches.is_clean() && native_idle {
            self.monitor.phase = RecoveryPhase::IdleVerified;
            self.disarmed = true;
        }
        phase
    }
}

impl Drop for NonIdleStopGuard<'_> {
    fn drop(&mut self) {
        if !self.disarmed && self.monitor.is_active() {
            self.monitor.request_safe_stop(
                "scope-exited-while-non-idle",
                self.latches,
                self.release_log,
            );
        }
    }
}

impl ActivityWrapper {
    /// Drives the complete unified mini-game lifecycle:
    /// `Sigil -> Select -> Play -> GamePart -> Rewards -> RepeatOrReturnToIdle`.
    /// Shares normalized intro/outro button locations via `SharedUiLayout`, guarantees
    /// active recovery monitoring, and drains safely instead of panic-stopping while non-idle.
    pub fn step_cycle_with<F>(
        &mut self,
        signals: &WrapperCycleSignals<'_>,
        layout: &SharedUiLayout,
        target_rounds: u32,
        rounds_done: &mut u32,
        cycle_phase: &mut WrapperCyclePhase,
        recovery: &mut RecoveryMonitor,
        supervisor: &DispatchSupervisor,
        verified: bool,
        mut run_game_part: F,
    ) -> WrapperCycleOutcome
    where
        F: FnMut(
            &MaelstromPermit,
            &mut InputLatchTracker,
            &mut Vec<InputEvent>,
        ) -> ActiveKernelControl,
    {
        let mut events = Vec::new();
        let mut action_submitted = false;
        let now_ms = signals.now_ms;
        let vw = signals.viewport_width.max(1);
        let vh = signals.viewport_height.max(1);

        if matches!(
            *cycle_phase,
            WrapperCyclePhase::Sigil
                | WrapperCyclePhase::Select
                | WrapperCyclePhase::Play
                | WrapperCyclePhase::GamePart
                | WrapperCyclePhase::Rewards
                | WrapperCyclePhase::RepeatOrReturnToIdle
        ) {
            recovery.arm_run(now_ms);
        }

        let Ok(permit) = MaelstromLease::acquire(
            supervisor,
            verified,
            false,
            Some(&mut self.safety_veto),
            signals.prompt_text,
            &mut self.latches,
            &mut events,
        ) else {
            if !matches!(
                *cycle_phase,
                WrapperCyclePhase::Idle | WrapperCyclePhase::Completed | WrapperCyclePhase::Failed
            ) {
                recovery.request_safe_stop(
                    "supervisor-or-veto-blocked-non-idle",
                    &mut self.latches,
                    &mut events,
                );
                *cycle_phase = WrapperCyclePhase::Paused;
            }
            return WrapperCycleOutcome {
                cycle_phase: *cycle_phase,
                rounds_completed: *rounds_done,
                target_rounds,
                events,
                action_submitted: false,
                recovery_phase: recovery.phase,
            };
        };

        // Resume cleanly from pause/recover onto observed screen state
        if matches!(
            *cycle_phase,
            WrapperCyclePhase::Paused | WrapperCyclePhase::Recovering
        ) {
            *cycle_phase = if signals.rewards_visible {
                WrapperCyclePhase::Rewards
            } else if signals.game_board_visible {
                WrapperCyclePhase::GamePart
            } else if signals.play_page_visible {
                WrapperCyclePhase::Play
            } else if signals.selector_visible {
                WrapperCyclePhase::Select
            } else {
                WrapperCyclePhase::Sigil
            };
        }

        match *cycle_phase {
            WrapperCyclePhase::Idle => {}
            WrapperCyclePhase::Sigil => {
                if signals.available_resource < self.config.min_resource_cost {
                    recovery.request_safe_stop(
                        "insufficient-resource",
                        &mut self.latches,
                        &mut events,
                    );
                    *cycle_phase = WrapperCyclePhase::ReturningToIdle;
                } else if signals.rewards_visible {
                    *cycle_phase = WrapperCyclePhase::Rewards;
                } else if signals.game_board_visible {
                    *cycle_phase = WrapperCyclePhase::GamePart;
                } else if signals.play_page_visible {
                    *cycle_phase = WrapperCyclePhase::Play;
                } else if signals.selector_visible {
                    *cycle_phase = WrapperCyclePhase::Select;
                } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                    && WrapperAction::TapKey(layout.sigil_key).emit(&permit, &mut events)
                {
                    action_submitted = true;
                    self.last_action_ms = now_ms;
                }
            }
            WrapperCyclePhase::Select => {
                if signals.game_board_visible {
                    *cycle_phase = WrapperCyclePhase::GamePart;
                } else if signals.play_page_visible {
                    *cycle_phase = WrapperCyclePhase::Play;
                } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                    && SharedUiLayout::wrapper_action_click(layout.select_button, vw, vh)
                        .emit(&permit, &mut events)
                {
                    action_submitted = true;
                    self.last_action_ms = now_ms;
                }
            }
            WrapperCyclePhase::Play => {
                if signals.game_board_visible {
                    *cycle_phase = WrapperCyclePhase::GamePart;
                } else if signals.rewards_visible {
                    *cycle_phase = WrapperCyclePhase::Rewards;
                } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms
                    && SharedUiLayout::wrapper_action_click(layout.play_button, vw, vh)
                        .emit(&permit, &mut events)
                {
                    action_submitted = true;
                    self.last_action_ms = now_ms;
                }
            }
            WrapperCyclePhase::GamePart => {
                if signals.rewards_visible {
                    CommandSink::release_all(&permit, &mut self.latches, &mut events);
                    *cycle_phase = WrapperCyclePhase::Rewards;
                } else {
                    match run_game_part(&permit, &mut self.latches, &mut events) {
                        ActiveKernelControl::Continue { submitted } => {
                            action_submitted = submitted;
                        }
                        ActiveKernelControl::ExitEarly => {
                            CommandSink::release_all(&permit, &mut self.latches, &mut events);
                            let _ = SharedUiLayout::wrapper_action_click(
                                layout.early_exit_button,
                                vw,
                                vh,
                            )
                            .emit(&permit, &mut events);
                            action_submitted = true;
                            self.last_action_ms = now_ms;
                            *cycle_phase = WrapperCyclePhase::Rewards;
                        }
                        ActiveKernelControl::Completed => {
                            CommandSink::release_all(&permit, &mut self.latches, &mut events);
                            *cycle_phase = WrapperCyclePhase::Rewards;
                        }
                    }
                }
            }
            WrapperCyclePhase::Rewards => {
                if !signals.rewards_visible && !signals.game_board_visible {
                    *rounds_done += 1;
                    self.runs_completed += 1;
                    self.cooldown.record_success();
                    *cycle_phase = WrapperCyclePhase::RepeatOrReturnToIdle;
                } else if (now_ms - self.last_action_ms) >= self.config.action_interval_ms {
                    let wants_repeat = (*rounds_done + 1) < target_rounds;
                    let target_pt = if wants_repeat {
                        layout.play_again_button
                    } else {
                        layout.rewards_close_button
                    };
                    if SharedUiLayout::wrapper_action_click(target_pt, vw, vh)
                        .emit(&permit, &mut events)
                    {
                        action_submitted = true;
                        self.last_action_ms = now_ms;
                    }
                }
            }
            WrapperCyclePhase::RepeatOrReturnToIdle => {
                if *rounds_done < target_rounds
                    && signals.available_resource >= self.config.min_resource_cost
                {
                    *cycle_phase = if signals.game_board_visible {
                        WrapperCyclePhase::GamePart
                    } else if signals.play_page_visible {
                        WrapperCyclePhase::Play
                    } else if signals.selector_visible {
                        WrapperCyclePhase::Select
                    } else {
                        WrapperCyclePhase::Sigil
                    };
                } else {
                    recovery.request_safe_stop(
                        "cycle-budget-finished",
                        &mut self.latches,
                        &mut events,
                    );
                    *cycle_phase = WrapperCyclePhase::ReturningToIdle;
                }
            }
            WrapperCyclePhase::ReturningToIdle => {
                let rec = recovery.step_recovery(
                    now_ms,
                    &mut self.latches,
                    signals.native_idle_verified,
                    true,
                    &mut events,
                );
                if rec == RecoveryPhase::IdleVerified {
                    *cycle_phase = WrapperCyclePhase::Completed;
                }
            }
            WrapperCyclePhase::Completed
            | WrapperCyclePhase::Paused
            | WrapperCyclePhase::Recovering
            | WrapperCyclePhase::Failed => {}
        }

        WrapperCycleOutcome {
            cycle_phase: *cycle_phase,
            rounds_completed: *rounds_done,
            target_rounds,
            events,
            action_submitted,
            recovery_phase: recovery.phase,
        }
    }
}

// ---------------------------------------------------------------------------
// 7. Backend Memory Registry: Fresh-Run Validation, Shift Detection & Defrag
// ---------------------------------------------------------------------------

/// Descriptor for one mapped or deducible client memory region / hook endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryBlockDescriptor {
    pub block_id: String,
    pub region_kind: String,
    pub expected_base: u64,
    pub current_base: u64,
    pub pointer_offset: u64,
    pub byte_len: u32,
    pub build_hash: String,
    pub readable: bool,
    pub deducible_fallback: bool,
    pub priority: u8,
    pub last_verified_ms: f64,
}

/// Client-supplied memory baseline reported when a fresh run attaches or refreshes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientMemorySample {
    pub process_id: u32,
    pub image_hash: String,
    pub module_base: u64,
    /// `(block_id, observed_base, observed_offset, readable)`
    pub observed_blocks: Vec<(String, u64, u64, bool)>,
}

/// Recorded pointer/base shift across client memory rebuilds or ASLR rebasing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryShiftEvent {
    pub block_id: String,
    pub old_base: u64,
    pub new_base: u64,
    pub offset_delta: i64,
}

/// Verification and defragmentation report produced at the start of every fresh Maelstrom run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryValidationReport {
    pub fresh_run_id: u64,
    pub validated_at_ms: f64,
    pub build_hash_matched: bool,
    pub shifts_detected: Vec<MemoryShiftEvent>,
    pub invalidated_blocks: Vec<String>,
    pub active_available_blocks: Vec<String>,
    pub compacted_slots: usize,
    pub fragmentation_ratio_before: f32,
    pub fragmentation_ratio_after: f32,
    pub broadcast_ready: bool,
}

/// Compacted snapshot of all currently available mapped/deducible data for the server broadcast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AvailableDataManifest {
    pub run_id: u64,
    pub build_hash: String,
    pub active_blocks: Vec<MemoryBlockDescriptor>,
    pub deducible_only_blocks: Vec<String>,
    pub derived_kv: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildHashCandidateRecord {
    pub observed_hash: String,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub review_status: String,
}

/// Houses backend client memory descriptors, detects ASLR/patch shifts on every fresh run,
/// defragments dead/unverified regions, and produces the broadcast manifest.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryMapRegistry {
    pub expected_build_hash: String,
    pub observed_candidate: Option<BuildHashCandidateRecord>,
    pub slots: Vec<Option<MemoryBlockDescriptor>>,
    pub run_counter: u64,
    pub last_report: Option<MemoryValidationReport>,
}

impl MemoryMapRegistry {
    pub fn new(expected_build_hash: impl Into<String>) -> Self {
        Self {
            expected_build_hash: expected_build_hash.into(),
            observed_candidate: None,
            slots: Vec::new(),
            run_counter: 0,
            last_report: None,
        }
    }

    /// Automatically records a candidate build-hash shift without bypassing review:
    /// unreviewed hashes fail closed on non-deducible memory blocks until owner-accepted.
    pub fn observe_build_hash_shift(&mut self, now_ms: f64, observed_hash: &str) -> bool {
        let trimmed = observed_hash.trim();
        if trimmed.is_empty() || self.expected_build_hash.eq_ignore_ascii_case(trimmed) {
            return false;
        }
        let ts = now_ms.max(0.0) as u64;
        match self.observed_candidate.as_mut() {
            Some(c) if c.observed_hash.eq_ignore_ascii_case(trimmed) => {
                c.last_seen_ms = ts;
                false
            }
            _ => {
                self.observed_candidate = Some(BuildHashCandidateRecord {
                    observed_hash: trimmed.to_string(),
                    first_seen_ms: ts,
                    last_seen_ms: ts,
                    review_status: "candidate-unreviewed".to_string(),
                });
                true
            }
        }
    }

    pub fn accept_build_hash(&mut self, approved_hash: impl Into<String>) {
        let hash = approved_hash.into();
        self.expected_build_hash = hash;
        self.observed_candidate = None;
    }

    pub fn register_block(&mut self, block: MemoryBlockDescriptor) {
        if let Some(existing) = self
            .slots
            .iter_mut()
            .flatten()
            .find(|b| b.block_id == block.block_id)
        {
            *existing = block;
        } else {
            self.slots.push(Some(block));
        }
    }

    pub fn fragmentation_ratio(&self) -> f32 {
        if self.slots.is_empty() {
            return 0.0;
        }
        let dead_or_holes = self
            .slots
            .iter()
            .filter(|slot| match slot {
                None => true,
                Some(b) => !b.readable && !b.deducible_fallback,
            })
            .count();
        (dead_or_holes as f32) / (self.slots.len() as f32)
    }

    /// Validates registered memory descriptors against client-reported memory on a fresh run,
    /// tracks memory shifts, invalidates stale unreadable blocks, and defragments the table.
    pub fn validate_fresh_run(
        &mut self,
        now_ms: f64,
        sample: &ClientMemorySample,
    ) -> MemoryValidationReport {
        self.run_counter += 1;
        let run_id = self.run_counter;
        let frag_before = self.fragmentation_ratio();
        let build_hash_matched = self.expected_build_hash.is_empty()
            || self
                .expected_build_hash
                .eq_ignore_ascii_case(&sample.image_hash);
        if !build_hash_matched {
            let _ = self.observe_build_hash_shift(now_ms, &sample.image_hash);
        }

        let mut shifts_detected = Vec::new();
        let mut invalidated_blocks = Vec::new();

        for slot in &mut self.slots {
            let Some(block) = slot.as_mut() else {
                continue;
            };
            if !build_hash_matched {
                block.readable = false;
                if !block.deducible_fallback {
                    invalidated_blocks.push(block.block_id.clone());
                }
                continue;
            }
            if let Some((_, obs_base, obs_offset, readable)) = sample
                .observed_blocks
                .iter()
                .find(|(id, _, _, _)| id == &block.block_id)
            {
                if *obs_base != block.current_base || *obs_offset != block.pointer_offset {
                    let delta = (*obs_offset as i128 - block.pointer_offset as i128)
                        .clamp(i64::MIN as i128, i64::MAX as i128)
                        as i64;
                    shifts_detected.push(MemoryShiftEvent {
                        block_id: block.block_id.clone(),
                        old_base: block.current_base,
                        new_base: *obs_base,
                        offset_delta: delta,
                    });
                    block.current_base = *obs_base;
                    block.pointer_offset = *obs_offset;
                }
                block.readable = *readable;
                if *readable {
                    block.last_verified_ms = now_ms;
                } else if !block.deducible_fallback {
                    invalidated_blocks.push(block.block_id.clone());
                }
            } else {
                block.readable = false;
                if !block.deducible_fallback {
                    invalidated_blocks.push(block.block_id.clone());
                }
            }
        }

        let compacted_slots = self.defragment_availability();
        let frag_after = self.fragmentation_ratio();
        let active_available_blocks: Vec<String> = self
            .slots
            .iter()
            .flatten()
            .filter(|b| b.readable || b.deducible_fallback)
            .map(|b| b.block_id.clone())
            .collect();

        let report = MemoryValidationReport {
            fresh_run_id: run_id,
            validated_at_ms: now_ms,
            build_hash_matched,
            shifts_detected,
            invalidated_blocks,
            active_available_blocks,
            compacted_slots,
            fragmentation_ratio_before: frag_before,
            fragmentation_ratio_after: frag_after,
            broadcast_ready: !self.slots.is_empty(),
        };
        self.last_report = Some(report.clone());
        report
    }

    /// Defragments available memory entries by removing empty/dead holes and compacting
    /// active/deducible blocks in descending priority order. Returns number of purged holes.
    pub fn defragment_availability(&mut self) -> usize {
        let original_len = self.slots.len();
        let mut live: Vec<MemoryBlockDescriptor> = self
            .slots
            .drain(..)
            .flatten()
            .filter(|b| b.readable || b.deducible_fallback)
            .collect();
        live.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.block_id.cmp(&b.block_id))
        });
        let removed = original_len.saturating_sub(live.len());
        self.slots = live.into_iter().map(Some).collect();
        removed
    }

    /// Builds the manifest broadcast by Maelstrom's data server.
    pub fn manifest(&self) -> AvailableDataManifest {
        let mut active_blocks = Vec::new();
        let mut deducible_only_blocks = Vec::new();
        for b in self.slots.iter().flatten() {
            if b.readable {
                active_blocks.push(b.clone());
            } else if b.deducible_fallback {
                deducible_only_blocks.push(b.block_id.clone());
            }
        }
        let mut derived_kv = BTreeMap::new();
        derived_kv.insert("run_id".to_string(), format!("{}", self.run_counter));
        derived_kv.insert(
            "active_memory_count".to_string(),
            format!("{}", active_blocks.len()),
        );
        derived_kv.insert(
            "deducible_fallback_count".to_string(),
            format!("{}", deducible_only_blocks.len()),
        );
        AvailableDataManifest {
            run_id: self.run_counter,
            build_hash: self.expected_build_hash.clone(),
            active_blocks,
            deducible_only_blocks,
            derived_kv,
        }
    }
}

// ---------------------------------------------------------------------------
// 8. "Google Maps" Navigation Router: Here -> X + Motion Primitives + Training Loop
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MotionPrimitive {
    WalkForward { heading_deg: f64, duration_ms: f64 },
    TurnTo { heading_deg: f64 },
    InteractPortal { prompt: String },
    WaitTransition { expected_zone: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapEdge {
    pub from: String,
    pub to: String,
    pub base_cost_ms: f64,
    pub heading_deg: f64,
    pub distance_units: f64,
    pub primitive: MotionPrimitive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionTrainingSample {
    pub from: String,
    pub to: String,
    pub observed_duration_ms: f64,
    pub arrival_error_units: f64,
    pub succeeded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutePlan {
    pub origin: String,
    pub destination: String,
    pub total_estimated_ms: f64,
    pub hops: Vec<MapEdge>,
}

/// "Google Maps"-style zone & waypoint router combining graph shortest-path search,
/// composable motion primitives, and closed-loop training calibration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MapRouter {
    pub edges: Vec<MapEdge>,
    pub aliases: BTreeMap<String, String>,
    pub training_samples: Vec<MotionTrainingSample>,
}

impl MapRouter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_edge(&mut self, edge: MapEdge) {
        self.edges.push(edge);
    }

    pub fn register_alias(&mut self, alias: impl Into<String>, canonical_node: impl Into<String>) {
        self.aliases
            .insert(alias.into().to_ascii_lowercase(), canonical_node.into());
    }

    pub fn resolve_node(&self, query: &str) -> String {
        let key = query.trim().to_ascii_lowercase();
        if let Some(mapped) = self.aliases.get(&key) {
            return mapped.clone();
        }
        if let Some(stripped) = key
            .strip_prefix("wizardcity_")
            .or_else(|| key.strip_prefix("wizardcity/"))
        {
            if let Some(mapped) = self.aliases.get(stripped) {
                return mapped.clone();
            }
            return stripped.to_string();
        }
        query.trim().to_string()
    }

    /// Feeds real or replay execution evidence back into edge cost estimation (loop closure).
    pub fn record_training_sample(&mut self, sample: MotionTrainingSample) {
        for edge in &mut self.edges {
            if edge.from.eq_ignore_ascii_case(&sample.from)
                && edge.to.eq_ignore_ascii_case(&sample.to)
            {
                if sample.succeeded {
                    // Smooth EMA refinement from observed training duration
                    edge.base_cost_ms =
                        (edge.base_cost_ms * 0.7) + (sample.observed_duration_ms.max(50.0) * 0.3);
                } else {
                    edge.base_cost_ms *= 1.5;
                }
            }
        }
        self.training_samples.push(sample);
    }

    /// Computes shortest route from `here` -> `destination_x` using Dijkstra over trained edge costs.
    pub fn route(&self, here: &str, destination_x: &str) -> Result<RoutePlan, String> {
        let origin = self.resolve_node(here);
        let destination = self.resolve_node(destination_x);
        if origin.eq_ignore_ascii_case(&destination) {
            return Ok(RoutePlan {
                origin,
                destination,
                total_estimated_ms: 0.0,
                hops: Vec::new(),
            });
        }

        let mut dist: BTreeMap<String, f64> = BTreeMap::new();
        let mut prev: BTreeMap<String, MapEdge> = BTreeMap::new();
        let mut unvisited: Vec<(String, f64)> = vec![(origin.clone(), 0.0)];
        dist.insert(origin.clone(), 0.0);

        while !unvisited.is_empty() {
            // Pop lowest-cost node deterministically without BinaryHeap/Ord float wrappers
            let mut best_idx = 0;
            for idx in 1..unvisited.len() {
                if unvisited[idx].1 < unvisited[best_idx].1 {
                    best_idx = idx;
                }
            }
            let (curr, curr_cost) = unvisited.swap_remove(best_idx);
            if curr.eq_ignore_ascii_case(&destination) {
                let mut hops = Vec::new();
                let mut cursor = curr;
                while let Some(edge) = prev.get(&cursor) {
                    hops.push(edge.clone());
                    if edge.from.eq_ignore_ascii_case(&origin) {
                        break;
                    }
                    cursor = edge.from.clone();
                }
                hops.reverse();
                return Ok(RoutePlan {
                    origin,
                    destination,
                    total_estimated_ms: curr_cost,
                    hops,
                });
            }

            if dist
                .get(&curr)
                .copied()
                .map_or(false, |d| curr_cost > d + 1e-6)
            {
                continue;
            }

            for edge in self
                .edges
                .iter()
                .filter(|e| e.from.eq_ignore_ascii_case(&curr))
            {
                let next_cost = curr_cost + edge.base_cost_ms.max(1.0);
                let is_better = dist
                    .get(&edge.to)
                    .copied()
                    .map_or(true, |existing| next_cost < existing);
                if is_better {
                    dist.insert(edge.to.clone(), next_cost);
                    prev.insert(edge.to.clone(), edge.clone());
                    unvisited.push((edge.to.clone(), next_cost));
                }
            }
        }

        Err(format!(
            "No connected route from '{}' to '{}'",
            origin, destination
        ))
    }
}

// ---------------------------------------------------------------------------
// 9. Weighted Direction Field & Experience Loop (Episode Recorder + Scorer + Profiles)
// ---------------------------------------------------------------------------

/// One candidate influence on desired heading. Never authority: source and
/// confidence must come from an owned, qualified observation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectionInfluence {
    pub name: String,
    pub heading_rad: f64,
    pub weight: f64,
    pub confidence: f64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectionFieldOptions {
    pub goal_deviation_limit: f64,
    pub smoothing_alpha: f64,
    pub deadband: f64,
}

impl Default for DirectionFieldOptions {
    fn default() -> Self {
        Self {
            goal_deviation_limit: 0.9,
            smoothing_alpha: 0.6,
            deadband: 0.15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectionResolution {
    pub heading_rad: f64,
    pub deviation_rad: f64,
    pub clamped: bool,
    pub rationale: String,
}

/// Game-neutral weighted direction field matching C# `DirectionFieldService`:
/// combines candidate influences into one desired heading, clamps deviation from
/// the active goal (hard constraint), applies deadband + low-pass smoothing, and
/// produces an explainable rationale. Non-finite/unqualified inputs fail closed.
pub struct DirectionField;

impl DirectionField {
    pub fn resolve(
        goal_heading: f64,
        influences: &[DirectionInfluence],
        options: &DirectionFieldOptions,
        previous_heading: Option<f64>,
    ) -> Result<DirectionResolution, &'static str> {
        if !goal_heading.is_finite()
            || !options.goal_deviation_limit.is_finite()
            || options.goal_deviation_limit < 0.0
            || !options.smoothing_alpha.is_finite()
            || options.smoothing_alpha < 0.0
            || options.smoothing_alpha > 1.0
            || !options.deadband.is_finite()
            || options.deadband < 0.0
            || previous_heading.map_or(false, |p| !p.is_finite())
        {
            return Err("Direction field inputs must be finite and bounded.");
        }

        let mut x = goal_heading.cos();
        let mut y = goal_heading.sin();
        for inf in influences {
            if inf.name.trim().is_empty()
                || inf.source.trim().is_empty()
                || !inf.heading_rad.is_finite()
                || !inf.weight.is_finite()
                || !inf.confidence.is_finite()
                || inf.confidence < 0.0
                || inf.confidence > 1.0
            {
                return Err("Each direction influence must be qualified.");
            }
            let strength = inf.weight * inf.confidence;
            x += inf.heading_rad.cos() * strength;
            y += inf.heading_rad.sin() * strength;
        }

        let mag = (x * x + y * y).sqrt();
        let mut desired = if mag < 1e-9 { goal_heading } else { y.atan2(x) };
        let dev = Self::delta(desired, goal_heading);
        let clamped = dev.abs() > options.goal_deviation_limit;
        if clamped {
            let signed_limit = if dev < 0.0 {
                -options.goal_deviation_limit
            } else {
                options.goal_deviation_limit
            };
            desired = Self::normalize_angle(goal_heading + signed_limit);
        }

        if let Some(prior) = previous_heading {
            let delta = Self::delta(desired, prior);
            desired = if delta.abs() <= options.deadband {
                Self::normalize_angle(prior)
            } else {
                Self::normalize_angle(prior + options.smoothing_alpha * delta)
            };
        }

        let final_deviation = Self::delta(desired, goal_heading);
        let resolved_heading = Self::normalize_angle(desired);
        Ok(DirectionResolution {
            heading_rad: resolved_heading,
            deviation_rad: final_deviation,
            clamped,
            rationale: format!(
                "influences={}; deviation={:.3}; clamped={}",
                influences.len(),
                final_deviation,
                clamped
            ),
        })
    }

    pub fn normalize_angle(angle: f64) -> f64 {
        let two_pi = 2.0 * core::f64::consts::PI;
        let mut value = (angle + core::f64::consts::PI) % two_pi;
        if value < 0.0 {
            value += two_pi;
        }
        value - core::f64::consts::PI
    }

    pub fn delta(from: f64, to: f64) -> f64 {
        Self::normalize_angle(from - to)
    }
}

/// Versioned navigation/steering weight profile for offline A/B qualification and instant rollback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovementProfile {
    pub version: u32,
    pub name: String,
    pub enemy_repel_weight: f64,
    pub obstacle_repel_weight: f64,
    pub reagent_attract_weight: f64,
    pub field_options: DirectionFieldOptions,
    pub lookahead_distance: f64,
}

impl Default for MovementProfile {
    fn default() -> Self {
        Self {
            version: 1,
            name: "w101-baseline-v1".to_string(),
            enemy_repel_weight: 1.4,
            obstacle_repel_weight: 1.2,
            reagent_attract_weight: 0.45,
            field_options: DirectionFieldOptions::default(),
            lookahead_distance: 30.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeStep {
    pub timestamp_ms: f64,
    pub goal_heading_rad: f64,
    pub resolved_heading_rad: f64,
    pub deviation_rad: f64,
    pub influence_count: usize,
    pub clamped: bool,
    pub hazard_clearance: f64,
    pub forward_applied: bool,
    pub receipt_confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeRecord {
    pub episode_id: String,
    pub profile_version: u32,
    pub zone: String,
    pub destination: String,
    pub planned_distance: f64,
    pub traveled_distance: f64,
    pub started_ms: f64,
    pub ended_ms: f64,
    pub near_misses: u32,
    pub recovery_stops: u32,
    pub goal_completed: bool,
    pub cleanup_receipt_confirmed: bool,
    pub steps: Vec<EpisodeStep>,
}

/// Deterministic experience recorder capturing live or simulated runs step-by-step.
#[derive(Debug, Clone)]
pub struct EpisodeRecorder {
    pub record: EpisodeRecord,
    pub previous_heading: Option<f64>,
}

impl EpisodeRecorder {
    pub fn start(
        episode_id: impl Into<String>,
        profile_version: u32,
        zone: impl Into<String>,
        destination: impl Into<String>,
        planned_distance: f64,
        started_ms: f64,
    ) -> Self {
        Self {
            record: EpisodeRecord {
                episode_id: episode_id.into(),
                profile_version,
                zone: zone.into(),
                destination: destination.into(),
                planned_distance: planned_distance.max(0.0),
                traveled_distance: 0.0,
                started_ms,
                ended_ms: started_ms,
                near_misses: 0,
                recovery_stops: 0,
                goal_completed: false,
                cleanup_receipt_confirmed: false,
                steps: Vec::new(),
            },
            previous_heading: None,
        }
    }

    pub fn record_step(
        &mut self,
        timestamp_ms: f64,
        goal_heading_rad: f64,
        res: &DirectionResolution,
        influence_count: usize,
        hazard_clearance: f64,
        step_distance: f64,
        forward_applied: bool,
        receipt_confirmed: bool,
    ) {
        self.record.ended_ms = timestamp_ms;
        if step_distance.is_finite() && step_distance > 0.0 {
            self.record.traveled_distance += step_distance;
        }
        if hazard_clearance.is_finite() && hazard_clearance < 15.0 {
            self.record.near_misses += 1;
        }
        self.previous_heading = Some(res.heading_rad);
        self.record.steps.push(EpisodeStep {
            timestamp_ms,
            goal_heading_rad,
            resolved_heading_rad: res.heading_rad,
            deviation_rad: res.deviation_rad,
            influence_count,
            clamped: res.clamped,
            hazard_clearance,
            forward_applied,
            receipt_confirmed,
        });
    }

    pub fn finish(
        mut self,
        ended_ms: f64,
        recovery_stops: u32,
        goal_completed: bool,
        cleanup_receipt_confirmed: bool,
    ) -> EpisodeRecord {
        self.record.ended_ms = ended_ms;
        self.record.recovery_stops = recovery_stops;
        self.record.goal_completed = goal_completed;
        self.record.cleanup_receipt_confirmed = cleanup_receipt_confirmed;
        self.record
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeScore {
    pub efficiency: f64,
    pub smoothness: f64,
    pub safety: f64,
    pub goal_completion: f64,
    pub composite: f64,
    pub receipt_verified: bool,
}

pub struct EpisodeScorer;

impl EpisodeScorer {
    /// Scores efficiency, smoothness, safety, and goal completion.
    /// Hard invariant from `EXPERIENCE_AND_DIRECTION_WEIGHTS.md`: **no score without a receipt**.
    pub fn score(ep: &EpisodeRecord) -> Result<EpisodeScore, &'static str> {
        if !ep.cleanup_receipt_confirmed {
            return Err("Cannot score episode without verified cleanup/completion receipt");
        }
        if ep.steps.iter().any(|s| !s.receipt_confirmed) {
            return Err("Cannot score episode containing unconfirmed action receipts");
        }

        let efficiency = if ep.traveled_distance > 1e-6 && ep.planned_distance > 0.0 {
            (ep.planned_distance / ep.traveled_distance).clamp(0.0, 1.0)
        } else if ep.goal_completed {
            1.0
        } else {
            0.0
        };

        let mut total_turn = 0.0;
        for w in ep.steps.windows(2) {
            total_turn +=
                DirectionField::delta(w[1].resolved_heading_rad, w[0].resolved_heading_rad).abs();
        }
        let smoothness = 1.0 / (1.0 + total_turn / (ep.steps.len().max(1) as f64));

        let penalty = (ep.near_misses as f64) * 0.25 + (ep.recovery_stops as f64) * 0.20;
        let safety = (1.0 - penalty).clamp(0.0, 1.0);

        let goal_completion = if ep.goal_completed { 1.0 } else { 0.0 };
        let composite =
            efficiency * 0.30 + smoothness * 0.20 + safety * 0.30 + goal_completion * 0.20;

        Ok(EpisodeScore {
            efficiency,
            smoothness,
            safety,
            goal_completion,
            composite,
            receipt_verified: true,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbQualificationReport {
    pub baseline_version: u32,
    pub candidate_version: u32,
    pub qualified: bool,
    pub reason: String,
    pub baseline_composite: f64,
    pub candidate_composite: f64,
    pub baseline_std_dev: f64,
    pub candidate_std_dev: f64,
    pub baseline_completion_rate: f64,
    pub candidate_completion_rate: f64,
    pub baseline_recovery_stops: u32,
    pub candidate_recovery_stops: u32,
}

/// Versioned registry of `MovementProfile`s with A/B offline replay qualification and instant rollback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MovementProfileRegistry {
    pub active_version: u32,
    pub previous_version: Option<u32>,
    pub profiles: BTreeMap<u32, MovementProfile>,
}

impl Default for MovementProfileRegistry {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        let base = MovementProfile::default();
        profiles.insert(base.version, base);
        Self {
            active_version: 1,
            previous_version: None,
            profiles,
        }
    }
}

impl MovementProfileRegistry {
    pub fn active_profile(&self) -> MovementProfile {
        self.profiles
            .get(&self.active_version)
            .cloned()
            .unwrap_or_default()
    }

    pub fn register_candidate(&mut self, profile: MovementProfile) {
        self.profiles.insert(profile.version, profile);
    }

    /// Replays and compares saved episodes for baseline vs candidate profiles.
    /// Requires non-regression on goal completion and improved or equal composite/safety.
    pub fn qualify_ab(
        &self,
        baseline_version: u32,
        candidate_version: u32,
        baseline_episodes: &[EpisodeRecord],
        candidate_episodes: &[EpisodeRecord],
    ) -> Result<AbQualificationReport, &'static str> {
        if !self.profiles.contains_key(&baseline_version)
            || !self.profiles.contains_key(&candidate_version)
        {
            return Err("Unknown baseline or candidate profile version");
        }
        if baseline_episodes.is_empty() || candidate_episodes.is_empty() {
            return Err("A/B qualification requires saved replay episodes for both profiles");
        }

        let summarize = |eps: &[EpisodeRecord]| -> Result<(f64, f64, f64, u32), &'static str> {
            let mut comps = Vec::with_capacity(eps.len());
            let mut sum_comp = 0.0;
            let mut sum_goal = 0.0;
            let mut sum_stops = 0_u32;
            for e in eps {
                let s = EpisodeScorer::score(e)?;
                comps.push(s.composite);
                sum_comp += s.composite;
                sum_goal += s.goal_completion;
                sum_stops = sum_stops.saturating_add(e.recovery_stops);
            }
            let n = eps.len() as f64;
            let mean = sum_comp / n;
            let var = comps.iter().map(|c| (c - mean) * (c - mean)).sum::<f64>() / n;
            Ok((mean, var.sqrt(), sum_goal / n, sum_stops))
        };

        let (base_comp, base_std, base_goal, base_stops) = summarize(baseline_episodes)?;
        let (cand_comp, cand_std, cand_goal, cand_stops) = summarize(candidate_episodes)?;
        let qualified =
            cand_goal + 1e-9 >= base_goal && cand_stops <= base_stops && cand_comp > base_comp;
        let reason = if cand_goal + 1e-9 < base_goal {
            "Rejected: candidate regressed goal completion rate".to_string()
        } else if cand_stops > base_stops {
            "Rejected: candidate regressed safety (more recovery stops)".to_string()
        } else if cand_comp <= base_comp {
            "Rejected: candidate did not improve composite efficiency/safety score".to_string()
        } else {
            "Qualified: candidate improved score without goal or safety regression".to_string()
        };

        Ok(AbQualificationReport {
            baseline_version,
            candidate_version,
            qualified,
            reason,
            baseline_composite: base_comp,
            candidate_composite: cand_comp,
            baseline_std_dev: base_std,
            candidate_std_dev: cand_std,
            baseline_completion_rate: base_goal,
            candidate_completion_rate: cand_goal,
            baseline_recovery_stops: base_stops,
            candidate_recovery_stops: cand_stops,
        })
    }

    /// Owner/coordinator adoption of a qualified profile, keeping previous version for instant rollback.
    pub fn adopt(
        &mut self,
        candidate_version: u32,
        owner_approved: bool,
    ) -> Result<(), &'static str> {
        if !owner_approved {
            return Err("Profile adoption requires explicit owner/coordinator approval");
        }
        if !self.profiles.contains_key(&candidate_version) {
            return Err("Candidate profile version not registered");
        }
        if candidate_version != self.active_version {
            self.previous_version = Some(self.active_version);
            self.active_version = candidate_version;
        }
        Ok(())
    }

    pub fn rollback(&mut self) -> Result<u32, &'static str> {
        let Some(prev) = self.previous_version else {
            return Err("No previous profile version available for rollback");
        };
        self.previous_version = Some(self.active_version);
        self.active_version = prev;
        Ok(self.active_version)
    }
}

// ---------------------------------------------------------------------------
// 11. Aerospace Dual-Channel Sensor Voting (Memory vs Visual HUD)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelVoteResult {
    pub agreed: bool,
    pub selected_state: String,
    pub fallback_to_visual: bool,
    pub reason: String,
}

/// Aerospace dual-channel monitor comparing memory-hook state against visual/UI pane state.
/// On disagreement, trips safe fallback rather than actuating on corrupted offsets.
pub struct DualChannelVoter;

impl DualChannelVoter {
    pub fn vote(memory_state: &str, visual_state: &str) -> ChannelVoteResult {
        let mem = memory_state.trim();
        let vis = visual_state.trim();
        let mem_unknown = mem.is_empty() || mem.eq_ignore_ascii_case("Unknown");
        let vis_unknown = vis.is_empty() || vis.eq_ignore_ascii_case("Unknown");

        if mem_unknown && vis_unknown {
            return ChannelVoteResult {
                agreed: false,
                selected_state: "Unknown".to_string(),
                fallback_to_visual: true,
                reason: "Both memory and visual channels unavailable; fail closed".to_string(),
            };
        }
        if mem_unknown {
            return ChannelVoteResult {
                agreed: true,
                selected_state: vis.to_string(),
                fallback_to_visual: true,
                reason: "Memory channel unavailable; using visual deducible state".to_string(),
            };
        }
        if vis_unknown {
            return ChannelVoteResult {
                agreed: true,
                selected_state: mem.to_string(),
                fallback_to_visual: false,
                reason: "Visual channel unavailable; using validated memory state".to_string(),
            };
        }
        if mem.eq_ignore_ascii_case(vis) {
            return ChannelVoteResult {
                agreed: true,
                selected_state: vis.to_string(),
                fallback_to_visual: false,
                reason: "Memory and visual channels agree".to_string(),
            };
        }

        ChannelVoteResult {
            agreed: false,
            selected_state: vis.to_string(),
            fallback_to_visual: true,
            reason: format!(
                "Dual-channel disagreement (memory='{}' vs visual='{}'); failing closed to visual/idle",
                mem, vis
            ),
        }
    }
}

// ---------------------------------------------------------------------------
// 12. Radar/Guidance Kinematic Innovation Gate (Outlier Rejection)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InnovationGateVerdict {
    pub accepted: bool,
    pub displacement: f64,
    pub max_allowed_displacement: f64,
    pub reason: String,
}

/// Innovation residual gate rejecting impossible coordinate teleports / stale hook spikes.
#[derive(Debug, Clone)]
pub struct KinematicInnovationGate {
    pub max_speed_units_per_sec: f64,
    pub margin_units: f64,
    last_sample: Option<(f64, f64, f64)>, // (x, y, time_ms)
}

impl Default for KinematicInnovationGate {
    fn default() -> Self {
        Self {
            max_speed_units_per_sec: 400.0,
            margin_units: 35.0,
            last_sample: None,
        }
    }
}

impl KinematicInnovationGate {
    pub fn evaluate(&mut self, x: f64, y: f64, time_ms: f64) -> InnovationGateVerdict {
        if !x.is_finite() || !y.is_finite() || !time_ms.is_finite() || time_ms < 0.0 {
            return InnovationGateVerdict {
                accepted: false,
                displacement: f64::NAN,
                max_allowed_displacement: 0.0,
                reason: "Non-finite telemetry rejected by innovation gate".to_string(),
            };
        }
        let Some((px, py, pt)) = self.last_sample else {
            self.last_sample = Some((x, y, time_ms));
            return InnovationGateVerdict {
                accepted: true,
                displacement: 0.0,
                max_allowed_displacement: self.margin_units,
                reason: "Initial pose locked".to_string(),
            };
        };
        let dt_ms = time_ms - pt;
        if dt_ms < 0.0 {
            return InnovationGateVerdict {
                accepted: false,
                displacement: 0.0,
                max_allowed_displacement: 0.0,
                reason: "Non-monotonic pose timestamp rejected".to_string(),
            };
        }
        let disp = (x - px).hypot(y - py);
        let max_disp = self.max_speed_units_per_sec.max(1.0) * (dt_ms / 1000.0) + self.margin_units;
        if disp > max_disp {
            InnovationGateVerdict {
                accepted: false,
                displacement: disp,
                max_allowed_displacement: max_disp,
                reason: format!(
                    "Pose teleport outlier rejected: disp={:.1} > allowed={:.1}",
                    disp, max_disp
                ),
            }
        } else {
            self.last_sample = Some((x, y, time_ms));
            InnovationGateVerdict {
                accepted: true,
                displacement: disp,
                max_allowed_displacement: max_disp,
                reason: "Pose innovation within kinematic envelope".to_string(),
            }
        }
    }

    pub fn reset(&mut self) {
        self.last_sample = None;
    }
}

// ---------------------------------------------------------------------------
// 13. Autonomous-Vehicle Shadow Mode Observer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowObservationSample {
    pub timestamp_ms: f64,
    pub predicted_heading_rad: f64,
    pub human_heading_rad: f64,
    pub angular_error_rad: f64,
    pub agreement_cosine: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowComparisonReport {
    pub sample_count: usize,
    pub mean_angular_error_deg: f64,
    pub mean_agreement_cosine: f64,
    pub aligned_ratio: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowDisagreementBookmark {
    pub timestamp_ms: f64,
    pub predicted_heading_rad: f64,
    pub human_heading_rad: f64,
    pub angular_error_deg: f64,
}

/// Zero-input observer comparing silent Maelstrom heading predictions against actual operator play.
#[derive(Debug, Clone, Default)]
pub struct ShadowObserver {
    pub samples: Vec<ShadowObservationSample>,
}

impl ShadowObserver {
    pub fn record(
        &mut self,
        timestamp_ms: f64,
        predicted_heading_rad: f64,
        human_heading_rad: f64,
    ) {
        if !timestamp_ms.is_finite()
            || !predicted_heading_rad.is_finite()
            || !human_heading_rad.is_finite()
        {
            return;
        }
        let err = DirectionField::delta(predicted_heading_rad, human_heading_rad).abs();
        let cos = err.cos();
        self.samples.push(ShadowObservationSample {
            timestamp_ms,
            predicted_heading_rad,
            human_heading_rad,
            angular_error_rad: err,
            agreement_cosine: cos,
        });
    }

    pub fn report(&self) -> ShadowComparisonReport {
        if self.samples.is_empty() {
            return ShadowComparisonReport {
                sample_count: 0,
                mean_angular_error_deg: 0.0,
                mean_agreement_cosine: 0.0,
                aligned_ratio: 0.0,
            };
        }
        let n = self.samples.len() as f64;
        let mean_err_deg = self
            .samples
            .iter()
            .map(|s| s.angular_error_rad.to_degrees())
            .sum::<f64>()
            / n;
        let mean_cos = self.samples.iter().map(|s| s.agreement_cosine).sum::<f64>() / n;
        let aligned = self
            .samples
            .iter()
            .filter(|s| s.angular_error_rad <= 0.35)
            .count() as f64
            / n;
        ShadowComparisonReport {
            sample_count: self.samples.len(),
            mean_angular_error_deg: mean_err_deg,
            mean_agreement_cosine: mean_cos,
            aligned_ratio: aligned,
        }
    }

    /// Returns automatic replay bookmark timestamps wherever operator input diverged
    /// from Maelstrom's silent prediction by more than `threshold_rad`.
    pub fn disagreement_bookmarks(&self, threshold_rad: f64) -> Vec<ShadowDisagreementBookmark> {
        self.samples
            .iter()
            .filter(|s| s.angular_error_rad > threshold_rad)
            .map(|s| ShadowDisagreementBookmark {
                timestamp_ms: s.timestamp_ms,
                predicted_heading_rad: s.predicted_heading_rad,
                human_heading_rad: s.human_heading_rad,
                angular_error_deg: s.angular_error_rad.to_degrees(),
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// 14. Aircraft Black-Box Flight Recorder WAL Ring Buffer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlightRecorderFrame {
    pub sequence: u64,
    pub timestamp_ms: f64,
    pub zone: String,
    pub pose_xy: Option<(f64, f64)>,
    pub yaw_rad: Option<f64>,
    pub predicted_heading_rad: Option<f64>,
    pub rationale: String,
    pub recovery_phase: RecoveryPhase,
    pub sensor_agreed: bool,
    pub action_count: usize,
    pub incident_tag: Option<String>,
}

/// Fixed-capacity ring buffer capturing recent causal frames for deterministic post-incident replay.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlightRecorderBuffer {
    capacity: usize,
    next_seq: u64,
    frames: VecDeque<FlightRecorderFrame>,
}

impl Default for FlightRecorderBuffer {
    fn default() -> Self {
        Self::new(128)
    }
}

impl FlightRecorderBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(8);
        Self {
            capacity: cap,
            next_seq: 0,
            frames: VecDeque::with_capacity(cap),
        }
    }

    pub fn record(&mut self, mut frame: FlightRecorderFrame) {
        self.next_seq += 1;
        frame.sequence = self.next_seq;
        if self.frames.len() >= self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    pub fn dump_snapshot(&self, tag: impl Into<String>) -> Vec<FlightRecorderFrame> {
        let tag_str = tag.into();
        self.frames
            .iter()
            .cloned()
            .map(|mut f| {
                if f.incident_tag.is_none() {
                    f.incident_tag = Some(tag_str.clone());
                }
                f
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 15. Kubernetes / Terraform Declarative Reconciliation Loop
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconcileAction {
    NoopConverged,
    AcquireSigil,
    ConfirmSelect,
    PressPlay,
    PlayRound,
    ClaimOrRepeat,
    ReturnSafeIdle,
    HaltSensorMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileDiff {
    pub converged: bool,
    pub action: ReconcileAction,
    pub reason: String,
}

/// Pure declarative controller computing minimal idempotent transition from observed -> desired phase.
pub struct DeclarativeReconciler;

impl DeclarativeReconciler {
    pub fn reconcile(
        desired: WrapperCyclePhase,
        observed: WrapperCyclePhase,
        sensor_agreed: bool,
        lease_valid: bool,
    ) -> ReconcileDiff {
        if !sensor_agreed {
            return ReconcileDiff {
                converged: false,
                action: ReconcileAction::HaltSensorMismatch,
                reason: "Channel disagreement detected; drop to safe idle".to_string(),
            };
        }
        if !lease_valid && desired != WrapperCyclePhase::Idle {
            return ReconcileDiff {
                converged: false,
                action: ReconcileAction::ReturnSafeIdle,
                reason: "Input lease expired or unowned; converging to Idle".to_string(),
            };
        }
        if desired == observed {
            return ReconcileDiff {
                converged: true,
                action: ReconcileAction::NoopConverged,
                reason: "Observed phase equals desired phase".to_string(),
            };
        }
        let action = match observed {
            WrapperCyclePhase::Sigil => ReconcileAction::AcquireSigil,
            WrapperCyclePhase::Select => ReconcileAction::ConfirmSelect,
            WrapperCyclePhase::Play => ReconcileAction::PressPlay,
            WrapperCyclePhase::GamePart => ReconcileAction::PlayRound,
            WrapperCyclePhase::Rewards => ReconcileAction::ClaimOrRepeat,
            WrapperCyclePhase::Idle
            | WrapperCyclePhase::RepeatOrReturnToIdle
            | WrapperCyclePhase::ReturningToIdle
            | WrapperCyclePhase::Completed
            | WrapperCyclePhase::Recovering
            | WrapperCyclePhase::Paused
            | WrapperCyclePhase::Failed => match desired {
                WrapperCyclePhase::Sigil | WrapperCyclePhase::GamePart => {
                    ReconcileAction::AcquireSigil
                }
                _ => ReconcileAction::ReturnSafeIdle,
            },
        };
        ReconcileDiff {
            converged: false,
            action,
            reason: format!("Reconciling {:?} -> {:?}", observed, desired),
        }
    }
}

// ---------------------------------------------------------------------------
// 16. Continuous UI-Tree / Hook Telemetry & Edge-Triggered Outputs Engine
// ---------------------------------------------------------------------------

/// Continuous snapshot ingested from UI-tree observers and passive read-only hooks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UiTreeTelemetrySnapshot {
    pub timestamp_ms: f64,
    pub zone: String,
    pub scene: String,
    pub interaction_title: Option<String>,
    pub is_loading: bool,
    pub in_dialogue: bool,
    pub in_menu: bool,
    pub in_combat: bool,
    pub native_idle: bool,
    pub visible_controls: Vec<String>,
    pub passive_hook_kv: BTreeMap<String, String>,
    #[serde(default)]
    pub reagent_observed: bool,
    #[serde(default)]
    pub wooden_chest_observed: bool,
    #[serde(default)]
    pub new_quest_available: bool,
    #[serde(default)]
    pub turn_in_quest_ready: bool,
    #[serde(default)]
    pub quest_guide_arrow_heading: Option<f64>,
    /// Displayed HUD count, which can include zone transitions.
    #[serde(default)]
    pub quest_guide_arrow_distance: Option<u32>,
    #[serde(default)]
    pub quest_guide_arrow_screen_rad: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerKind {
    BuildHashShifted,
    UiPromptDetected,
    EnteringCombat,
    DialogueStarted,
    SensorDisagreement,
    ZoneChanged,
    IdleRestored,
    VitalsLow,
    ReagentObserved,
    WoodenChestObserved,
    NewQuestAvailable,
    TurnInQuestReady,
    QuestGuideArrowUpdated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggeredOutput {
    pub sequence: u64,
    pub timestamp_ms: f64,
    pub kind: TriggerKind,
    pub severity: String,
    pub message: String,
    pub recommended_action: String,
    pub metadata: BTreeMap<String, String>,
}

/// Edge-triggered runtime event bus converting continuous data-supply streams into
/// bounded, deduplicated triggered outputs without bypassing single input ownership.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TriggerBus {
    next_seq: u64,
    outputs: VecDeque<TriggeredOutput>,
    last_zone: Option<String>,
    last_prompt: Option<String>,
    was_in_combat: bool,
    was_in_dialogue: bool,
    was_idle: bool,
    last_candidate_hash: Option<String>,
    last_sensor_agreed: bool,
}

impl TriggerBus {
    pub fn new() -> Self {
        Self {
            last_sensor_agreed: true,
            ..Self::default()
        }
    }

    fn push(&mut self, mut item: TriggeredOutput) {
        self.next_seq += 1;
        item.sequence = self.next_seq;
        if self.outputs.len() >= 128 {
            self.outputs.pop_front();
        }
        self.outputs.push_back(item);
    }

    pub fn evaluate(
        &mut self,
        now_ms: f64,
        zone: &str,
        in_combat: bool,
        native_idle: bool,
        sensor_agreed: bool,
        health_ratio: Option<f64>,
        ui_tree: Option<&UiTreeTelemetrySnapshot>,
        candidate_hash: Option<&str>,
    ) {
        if let Some(hash) = candidate_hash {
            if self.last_candidate_hash.as_deref() != Some(hash) {
                self.last_candidate_hash = Some(hash.to_string());
                let mut meta = BTreeMap::new();
                meta.insert("candidate_hash".to_string(), hash.to_string());
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::BuildHashShifted,
                    severity: "warning".to_string(),
                    message: format!("Observed new unreviewed build hash: {}", hash),
                    recommended_action: "FailClosedMemoryAndAwaitReview".to_string(),
                    metadata: meta,
                });
            }
        }

        if !zone.is_empty() && self.last_zone.as_deref() != Some(zone) {
            let prev = self.last_zone.replace(zone.to_string());
            if prev.is_some() {
                let mut meta = BTreeMap::new();
                meta.insert("zone".to_string(), zone.to_string());
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::ZoneChanged,
                    severity: "info".to_string(),
                    message: format!("Zone transitioned to {}", zone),
                    recommended_action: "RefreshRouteAndMemoryDescriptors".to_string(),
                    metadata: meta,
                });
            }
        }

        if in_combat && !self.was_in_combat {
            self.push(TriggeredOutput {
                sequence: 0,
                timestamp_ms: now_ms,
                kind: TriggerKind::EnteringCombat,
                severity: "info".to_string(),
                message: "Combat transition detected by continuous runtime".to_string(),
                recommended_action: "EngageBoundedCombatOrHold".to_string(),
                metadata: BTreeMap::new(),
            });
        }
        self.was_in_combat = in_combat;

        if native_idle && !self.was_idle {
            self.push(TriggeredOutput {
                sequence: 0,
                timestamp_ms: now_ms,
                kind: TriggerKind::IdleRestored,
                severity: "info".to_string(),
                message: "Native Idle verified".to_string(),
                recommended_action: "ReadyForNextRoutine".to_string(),
                metadata: BTreeMap::new(),
            });
        }
        self.was_idle = native_idle;

        if !sensor_agreed && self.last_sensor_agreed {
            self.push(TriggeredOutput {
                sequence: 0,
                timestamp_ms: now_ms,
                kind: TriggerKind::SensorDisagreement,
                severity: "critical".to_string(),
                message: "Memory and visual channels disagree".to_string(),
                recommended_action: "PauseAndFallbackToVisual".to_string(),
                metadata: BTreeMap::new(),
            });
        }
        self.last_sensor_agreed = sensor_agreed;

        if let Some(hp) = health_ratio {
            if hp.is_finite() && hp < 0.35 {
                let mut meta = BTreeMap::new();
                meta.insert("health_ratio".to_string(), format!("{:.2}", hp));
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::VitalsLow,
                    severity: "warning".to_string(),
                    message: format!("Wizard health low ({:.0}%)", hp * 100.0),
                    recommended_action: "TriggerPotionOrSafetyRetreat".to_string(),
                    metadata: meta,
                });
            }
        }

        if let Some(tree) = ui_tree {
            if tree.in_dialogue && !self.was_in_dialogue {
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::DialogueStarted,
                    severity: "info".to_string(),
                    message: "Dialogue overlay detected in UI tree".to_string(),
                    recommended_action: "AdvanceDialogueOrHoldMovement".to_string(),
                    metadata: BTreeMap::new(),
                });
            }
            self.was_in_dialogue = tree.in_dialogue;

            let prompt = tree
                .interaction_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(p) = prompt {
                if self.last_prompt.as_deref() != Some(p) {
                    let mut meta = BTreeMap::new();
                    meta.insert("prompt".to_string(), p.to_string());
                    self.push(TriggeredOutput {
                        sequence: 0,
                        timestamp_ms: now_ms,
                        kind: TriggerKind::UiPromptDetected,
                        severity: "info".to_string(),
                        message: format!("Interaction prompt detected: {}", p),
                        recommended_action: "EvaluateInteractOrRoute".to_string(),
                        metadata: meta,
                    });
                }
                self.last_prompt = Some(p.to_string());
            } else {
                self.last_prompt = None;
            }

            if tree.reagent_observed {
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::ReagentObserved,
                    severity: "info".to_string(),
                    message: "Reagent candidate observed in UI/vision feed".to_string(),
                    recommended_action: "CollectReagent".to_string(),
                    metadata: BTreeMap::new(),
                });
            }
            if tree.wooden_chest_observed {
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::WoodenChestObserved,
                    severity: "info".to_string(),
                    message: "Wooden Chest observed".to_string(),
                    recommended_action: "OpenWoodenChest".to_string(),
                    metadata: BTreeMap::new(),
                });
            }
            if tree.new_quest_available {
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::NewQuestAvailable,
                    severity: "info".to_string(),
                    message: "New quest available from NPC".to_string(),
                    recommended_action: "AcceptNewQuestFromNpc".to_string(),
                    metadata: BTreeMap::new(),
                });
            }
            if tree.turn_in_quest_ready {
                self.push(TriggeredOutput {
                    sequence: 0,
                    timestamp_ms: now_ms,
                    kind: TriggerKind::TurnInQuestReady,
                    severity: "info".to_string(),
                    message: "Quest turn-in ready at NPC".to_string(),
                    recommended_action: "TurnInQuestAtNpc".to_string(),
                    metadata: BTreeMap::new(),
                });
            }
            if !tree.is_loading {
                let heading = tree.quest_guide_arrow_heading.filter(|v| v.is_finite());
                let screen = tree
                    .quest_guide_arrow_screen_rad
                    .filter(|v| v.is_finite() && v.abs() <= std::f64::consts::PI);
                let distance = tree.quest_guide_arrow_distance.filter(|v| *v <= 999_999);
                if heading.is_some() || screen.is_some() || distance.is_some() {
                    let mut meta = BTreeMap::new();
                    if let Some(v) = heading {
                        meta.insert("heading_rad".to_string(), format!("{v:.4}"));
                    }
                    if let Some(v) = screen {
                        meta.insert("screen_rad".to_string(), format!("{v:.4}"));
                    }
                    if let Some(v) = distance {
                        meta.insert("display_distance".to_string(), v.to_string());
                    }
                    self.push(TriggeredOutput {
                        sequence: 0,
                        timestamp_ms: now_ms,
                        kind: TriggerKind::QuestGuideArrowUpdated,
                        severity: "info".to_string(),
                        message: "Quest guide arrow updated".to_string(),
                        recommended_action: if heading.is_some() {
                            "FollowQuestGuideArrow"
                        } else {
                            "ObserveQuestGuide"
                        }
                        .to_string(),
                        metadata: meta,
                    });
                }
            }
        }
    }

    pub fn recent(&self) -> Vec<TriggeredOutput> {
        self.outputs.iter().cloned().collect()
    }

    pub fn drain(&mut self) -> Vec<TriggeredOutput> {
        self.outputs.drain(..).collect()
    }
}

// ---------------------------------------------------------------------------
// 17. Front-End Allowed by Default vs Per-Game Gated Back-End Interaction Layer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractionChannel {
    /// Front-of-house UI, window focus, normalized clicks, key pulses, overlay HUD.
    FrontendUi,
    /// Back-of-house read-only client memory probe / offset validation.
    BackendMemoryRead,
    /// Back-of-house client hook (e.g., pose/UI-tree hook).
    BackendHook,
    /// Back-of-house reviewed client-side write/action.
    BackendWrite,
    /// Excluded network/packet/binary manipulation.
    PacketOrBinaryInjection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendInteractionPolicy {
    pub game_id: String,
    pub allow_backend_memory_reads: bool,
    pub allow_backend_hooks: bool,
    pub allow_backend_writes: bool,
}

impl Default for BackendInteractionPolicy {
    /// Default generic policy: front-end UI only; back-end capabilities fail closed.
    fn default() -> Self {
        Self {
            game_id: "generic".to_string(),
            allow_backend_memory_reads: false,
            allow_backend_hooks: false,
            allow_backend_writes: false,
        }
    }
}

impl BackendInteractionPolicy {
    /// Wizard101 reviewed exception policy (`docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`).
    pub fn w101_exception_default() -> Self {
        Self {
            game_id: "wizard101".to_string(),
            allow_backend_memory_reads: true,
            allow_backend_hooks: true,
            allow_backend_writes: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionDecision {
    pub allowed: bool,
    pub channel: InteractionChannel,
    pub reason: String,
}

/// Enforces the architectural split:
/// - Front-end controller actions are allowed by default (single input owner still governs).
/// - Back-end interactions are strictly gated by per-game `BackendInteractionPolicy` + build-hash state.
pub struct InteractionLayer;

impl InteractionLayer {
    pub fn authorize(
        channel: InteractionChannel,
        policy: &BackendInteractionPolicy,
        build_hash_matched: bool,
    ) -> InteractionDecision {
        match channel {
            InteractionChannel::FrontendUi => InteractionDecision {
                allowed: true,
                channel,
                reason: "Frontend UI controller allowed by default".to_string(),
            },
            InteractionChannel::PacketOrBinaryInjection => InteractionDecision {
                allowed: false,
                channel,
                reason: "Packet/binary injection is permanently excluded".to_string(),
            },
            InteractionChannel::BackendMemoryRead => {
                if policy.allow_backend_memory_reads {
                    InteractionDecision {
                        allowed: true,
                        channel,
                        reason: format!("Backend memory read permitted for {}", policy.game_id),
                    }
                } else {
                    InteractionDecision {
                        allowed: false,
                        channel,
                        reason: format!("Backend memory read denied by {} policy", policy.game_id),
                    }
                }
            }
            InteractionChannel::BackendHook => {
                if policy.allow_backend_hooks && build_hash_matched {
                    InteractionDecision {
                        allowed: true,
                        channel,
                        reason: format!("Backend hook permitted for {}", policy.game_id),
                    }
                } else {
                    InteractionDecision {
                        allowed: false,
                        channel,
                        reason: if !build_hash_matched {
                            "Backend hook blocked: unreviewed/mismatched build hash".to_string()
                        } else {
                            format!("Backend hook denied by {} policy", policy.game_id)
                        },
                    }
                }
            }
            InteractionChannel::BackendWrite => {
                if policy.allow_backend_writes && build_hash_matched {
                    InteractionDecision {
                        allowed: true,
                        channel,
                        reason: format!("Backend write permitted for {}", policy.game_id),
                    }
                } else {
                    InteractionDecision {
                        allowed: false,
                        channel,
                        reason: format!("Backend write denied for {}", policy.game_id),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_supervisor::OperatingMode;

    #[test]
    fn test_lease_acquire_releases_latches_on_pause_and_veto() {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let mut veto = SafetyVetoFilter::default();
        let mut latches = InputLatchTracker::new();
        let mut events = Vec::new();

        let permit = MaelstromLease::acquire(
            &sup,
            true,
            false,
            Some(&mut veto),
            Some("Harvest"),
            &mut latches,
            &mut events,
        )
        .unwrap();
        CommandSink::set_exclusive_held_key(&permit, &mut latches, &mut events, Some(0x41));
        assert_eq!(latches.held_keys(), &[0x41]);
        assert_eq!(events, vec![InputEvent::KeyDown { key_code: 0x41 }]);

        // Crown shop veto triggers automatic latch release + ESC dismiss
        events.clear();
        let res = MaelstromLease::acquire(
            &sup,
            true,
            false,
            Some(&mut veto),
            Some("Buy Crowns Shop Offer"),
            &mut latches,
            &mut events,
        );
        assert_eq!(res.err(), Some(LeaseYieldReason::SafetyVetoed));
        assert!(latches.is_clean());
        assert!(events.contains(&InputEvent::KeyUp { key_code: 0x41 }));
        assert!(events.contains(&InputEvent::KeyDown { key_code: 0x1B }));
    }

    #[test]
    fn test_cue_sequence_and_intercept_lane_kernels() {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let mut latches = InputLatchTracker::new();
        let mut events = Vec::new();

        let mut cue = CueSequenceKernel::new(100.0);
        cue.load(vec![0x26, 0x28]);

        let permit =
            MaelstromLease::acquire(&sup, true, false, None, None, &mut latches, &mut events)
                .unwrap();
        assert_eq!(
            cue.step(&permit, 100.0, &mut events),
            CueStepOutcome::Dispatched {
                key_code: 0x26,
                index: 0,
                sequence_completed: false
            }
        );
        assert_eq!(
            cue.step(&permit, 150.0, &mut events),
            CueStepOutcome::WaitingInterval
        );
        assert_eq!(
            cue.step(&permit, 200.0, &mut events),
            CueStepOutcome::Dispatched {
                key_code: 0x28,
                index: 1,
                sequence_completed: true
            }
        );

        let mut lane = InterceptLaneKernel::new(LaneInterceptConfig::default());
        events.clear();
        let permit2 =
            MaelstromLease::acquire(&sup, true, false, None, None, &mut latches, &mut events)
                .unwrap();
        let (dir, _) = lane.step(
            &permit2,
            &[LaneEntity {
                x: 0.85,
                y: 0.8,
                is_hazard: false,
                priority: 1.0,
            }],
            &mut latches,
            &mut events,
        );
        assert_eq!(dir, InterceptDirective::MovePositive);
        assert_eq!(latches.held_keys(), &[0x44]);

        events.clear();
        let permit3 =
            MaelstromLease::acquire(&sup, true, false, None, None, &mut latches, &mut events)
                .unwrap();
        let (dir2, _) = lane.step(
            &permit3,
            &[LaneEntity {
                x: 0.54,
                y: 0.9,
                is_hazard: true,
                priority: 0.0,
            }],
            &mut latches,
            &mut events,
        );
        assert_eq!(dir2, InterceptDirective::MoveNegative);
        assert_eq!(latches.held_keys(), &[0x41]);
        assert!(events.contains(&InputEvent::KeyUp { key_code: 0x44 }));
    }

    #[test]
    fn test_generic_port_circuit_solver() {
        // 1x3 horizontal line: source(S) -- corner/straight -- sink(N)
        let base = [PORT_SOUTH, PORT_NORTH | PORT_SOUTH, PORT_NORTH];
        let rots = [0u8, 0u8, 0u8];
        let sol = solve_port_circuit(
            1,
            3,
            (0, 0),
            (0, 2),
            |_, _| true,
            |_, c| base[c],
            |_, c| rots[c],
            |_, c| c != 1,
        )
        .unwrap();
        assert_eq!(sol, vec![((0, 1), 1)]);
    }

    #[test]
    fn test_activity_wrapper_unified_lifecycle_timeout_and_cooldown() {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);

        let spec = ActivitySpec::new(
            "test.cue",
            "Test Cue Activity",
            ActivityKernelKind::CueSequence,
        )
        .with_wrapper(WrapperConfig {
            min_resource_cost: 2,
            action_interval_ms: 100.0,
            timeout_ms: Some(500.0),
            enter: WrapperAction::TapKey(0x58),
            select: WrapperAction::ClickAt(400, 480),
            early_exit: WrapperAction::ClickAt(320, 480),
            dismiss: WrapperAction::TapKey(0x20),
        })
        .with_failure_policy(1, 10_000.0);

        let mut wrapper = ActivityWrapper::from_spec(&spec);
        assert!(wrapper.start(0.0, 1).is_err());
        assert_eq!(wrapper.phase, WrapperPhase::ResourceExhausted);

        wrapper.start(0.0, 10).unwrap();
        assert_eq!(wrapper.phase, WrapperPhase::Entering);

        // 1. Entering emits TapKey('X')
        let s1 = wrapper.step_with(
            &WrapperSignals {
                now_ms: 100.0,
                available_resource: 10,
                menu_visible: false,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(s1.phase, WrapperPhase::Entering);
        assert!(s1.events.contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // 2. Menu visible -> Selecting emits ClickAt(400, 480)
        let _ = wrapper.step_with(
            &WrapperSignals {
                now_ms: 150.0,
                available_resource: 10,
                menu_visible: true,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        let s2 = wrapper.step_with(
            &WrapperSignals {
                now_ms: 250.0,
                available_resource: 10,
                menu_visible: true,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(s2.phase, WrapperPhase::Selecting);
        assert!(s2
            .events
            .contains(&InputEvent::MouseMove { x: 400, y: 480 }));

        // 3. Active kernel triggers early exit -> Exiting -> Dismissing -> Completed
        let s3 = wrapper.step_with(
            &WrapperSignals {
                now_ms: 300.0,
                available_resource: 10,
                menu_visible: false,
                active_visible: true,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::ExitEarly,
        );
        assert_eq!(s3.phase, WrapperPhase::Exiting);

        let s4 = wrapper.step_with(
            &WrapperSignals {
                now_ms: 400.0,
                available_resource: 10,
                menu_visible: false,
                active_visible: true,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert!(s4
            .events
            .contains(&InputEvent::MouseMove { x: 320, y: 480 }));

        let _ = wrapper.step_with(
            &WrapperSignals {
                now_ms: 420.0,
                available_resource: 10,
                menu_visible: false,
                active_visible: false,
                summary_visible: true,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        let s5 = wrapper.step_with(
            &WrapperSignals {
                now_ms: 450.0,
                available_resource: 10,
                menu_visible: false,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(s5.phase, WrapperPhase::Completed);
        assert_eq!(wrapper.runs_completed, 1);

        // 4. Timeout triggers cooldown lockout
        wrapper.start(1000.0, 10).unwrap();
        let s_to = wrapper.step_with(
            &WrapperSignals {
                now_ms: 1600.0,
                available_resource: 10,
                menu_visible: false,
                active_visible: false,
                summary_visible: false,
                prompt_text: None,
            },
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert!(matches!(s_to.phase, WrapperPhase::CooldownLocked { .. }));
        assert_eq!(wrapper.runs_failed, 1);
    }

    #[test]
    fn test_shared_cycle_sigil_select_play_game_rewards_repeat_and_recovery_idle() {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        let mut wrapper = ActivityWrapper::new(
            WrapperConfig {
                action_interval_ms: 100.0,
                ..WrapperConfig::default()
            },
            CooldownPolicyState::new(3, 60_000.0),
        );
        let layout = SharedUiLayout::w101_fairgrounds(NormalizedPoint::new_clamped(0.31, 0.42));
        let mut recovery = RecoveryMonitor::new(200.0);
        let mut phase = WrapperCyclePhase::Sigil;
        let mut rounds_done = 0u32;

        // 1. Sigil -> presses X
        let r1 = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 150.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: true,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert!(recovery.is_active());
        assert!(r1.events.contains(&InputEvent::KeyDown { key_code: 0x58 }));

        // 2. Selector visible -> transition then click shared select button
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 200.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: true,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(phase, WrapperCyclePhase::Select);

        let r_sel = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 300.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: true,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert!(r_sel
            .events
            .contains(&InputEvent::MouseMove { x: 310, y: 420 }));

        // 3. Play page -> clicks shared Play! at (500, 780)
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 350.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: true,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        let r_play = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 450.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: true,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(phase, WrapperCyclePhase::Play);
        assert!(r_play
            .events
            .contains(&InputEvent::MouseMove { x: 500, y: 780 }));

        // 4. GamePart -> completes -> Rewards -> PlayAgain (round 1 of 2)
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 500.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: true,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 600.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: true,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Completed,
        );
        assert_eq!(phase, WrapperCyclePhase::Rewards);
        let r_rew1 = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 750.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: true,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        // Round 1 of 2 -> clicks PlayAgain at (380, 800)
        assert!(r_rew1
            .events
            .contains(&InputEvent::MouseMove { x: 380, y: 800 }));

        // Finish round 1 dismissal -> RepeatOrReturnToIdle -> round 2
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 800.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(rounds_done, 1);
        assert_eq!(phase, WrapperCyclePhase::RepeatOrReturnToIdle);

        // Next tick sees game board directly -> skips back into round 2
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 850.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: true,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(phase, WrapperCyclePhase::GamePart);
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 900.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: true,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        let r_rew2 = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 1050.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: true,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        // Round 2 of 2 -> clicks Close at (500, 800)
        assert!(r_rew2
            .events
            .contains(&InputEvent::MouseMove { x: 500, y: 800 }));

        // Rewards dismissed -> RepeatOrReturnToIdle -> ReturningToIdle -> Quiet -> Completed
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 1100.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: false,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(rounds_done, 2);
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 1120.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: true,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(phase, WrapperCyclePhase::ReturningToIdle);
        let _ = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 1200.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: true,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        let r_done = wrapper.step_cycle_with(
            &WrapperCycleSignals {
                now_ms: 1450.0,
                available_resource: 10,
                viewport_width: 1000,
                viewport_height: 1000,
                sigil_prompt_visible: false,
                selector_visible: false,
                play_page_visible: false,
                game_board_visible: false,
                rewards_visible: false,
                native_idle_verified: true,
                prompt_text: None,
            },
            &layout,
            2,
            &mut rounds_done,
            &mut phase,
            &mut recovery,
            &sup,
            true,
            |_, _, _| ActiveKernelControl::Continue { submitted: false },
        );
        assert_eq!(r_done.cycle_phase, WrapperCyclePhase::Completed);
        assert_eq!(r_done.recovery_phase, RecoveryPhase::IdleVerified);
    }

    #[test]
    fn test_non_idle_stop_guard_drains_latches_into_recovery() {
        let mut monitor = RecoveryMonitor::new(300.0);
        let mut latches = InputLatchTracker::new();
        let mut events = Vec::new();
        latches.push_key_down(0x57, &mut events); // W held

        {
            let _guard = NonIdleStopGuard::enter(10.0, &mut monitor, &mut latches, &mut events);
            // Scope exits cleanly while still non-idle -> Drop releases W and enters DrainingNonIdle
        }
        assert!(latches.is_clean());
        assert_eq!(monitor.phase, RecoveryPhase::DrainingNonIdle);
        assert!(events.contains(&InputEvent::KeyUp { key_code: 0x57 }));

        let p1 = monitor.step_recovery(100.0, &mut latches, true, true, &mut events);
        assert_eq!(p1, RecoveryPhase::QuietVerification);
        let p2 = monitor.step_recovery(450.0, &mut latches, true, true, &mut events);
        assert_eq!(p2, RecoveryPhase::IdleVerified);
    }

    #[test]
    fn test_memory_registry_fresh_validation_detects_shifts_and_defragments() {
        let mut reg = MemoryMapRegistry::new("build-12fe6958");
        reg.register_block(MemoryBlockDescriptor {
            block_id: "wizard_pose".into(),
            region_kind: "pose".into(),
            expected_base: 0x1000,
            current_base: 0x1000,
            pointer_offset: 0x120,
            byte_len: 24,
            build_hash: "build-12fe6958".into(),
            readable: true,
            deducible_fallback: false,
            priority: 10,
            last_verified_ms: 0.0,
        });
        reg.register_block(MemoryBlockDescriptor {
            block_id: "stale_dead_hook".into(),
            region_kind: "legacy".into(),
            expected_base: 0x2000,
            current_base: 0x2000,
            pointer_offset: 0x40,
            byte_len: 8,
            build_hash: "build-12fe6958".into(),
            readable: true,
            deducible_fallback: false,
            priority: 1,
            last_verified_ms: 0.0,
        });
        reg.register_block(MemoryBlockDescriptor {
            block_id: "combat_hand".into(),
            region_kind: "ui".into(),
            expected_base: 0x3000,
            current_base: 0x3000,
            pointer_offset: 0x80,
            byte_len: 64,
            build_hash: "build-12fe6958".into(),
            readable: true,
            deducible_fallback: true, // Can still be deduced visually if pointer invalidates
            priority: 8,
            last_verified_ms: 0.0,
        });

        let sample = ClientMemorySample {
            process_id: 58724,
            image_hash: "build-12fe6958".into(),
            module_base: 0x7FF7_0000_0000,
            observed_blocks: vec![
                ("wizard_pose".into(), 0x1800, 0x138, true),
                ("stale_dead_hook".into(), 0x2000, 0x40, false),
            ],
        };
        let report = reg.validate_fresh_run(500.0, &sample);
        assert!(report.build_hash_matched);
        assert_eq!(report.shifts_detected.len(), 1);
        assert_eq!(report.shifts_detected[0].block_id, "wizard_pose");
        assert_eq!(report.shifts_detected[0].offset_delta, 0x18);
        assert_eq!(report.compacted_slots, 1); // stale_dead_hook purged
        assert_eq!(reg.fragmentation_ratio(), 0.0);

        let manifest = reg.manifest();
        assert_eq!(manifest.active_blocks.len(), 1);
        assert_eq!(
            manifest.deducible_only_blocks,
            vec!["combat_hand".to_string()]
        );
    }

    #[test]
    fn test_google_maps_router_and_training_calibration_loop() {
        let mut router = MapRouter::new();
        router.register_alias("pet games", "PetPavilion");
        router.add_edge(MapEdge {
            from: "Ravenwood".into(),
            to: "TheCommons".into(),
            base_cost_ms: 3000.0,
            heading_deg: 180.0,
            distance_units: 90.0,
            primitive: MotionPrimitive::WalkForward {
                heading_deg: 180.0,
                duration_ms: 3000.0,
            },
        });
        router.add_edge(MapEdge {
            from: "TheCommons".into(),
            to: "PetPavilion".into(),
            base_cost_ms: 4000.0,
            heading_deg: 90.0,
            distance_units: 120.0,
            primitive: MotionPrimitive::InteractPortal {
                prompt: "Enter Pet Pavilion".into(),
            },
        });

        let plan = router.route("Ravenwood", "pet games").unwrap();
        assert_eq!(plan.origin, "Ravenwood");
        assert_eq!(plan.destination, "PetPavilion");
        assert_eq!(plan.hops.len(), 2);
        assert!((plan.total_estimated_ms - 7000.0).abs() < 1e-6);

        // Close loop with faster observed run training data
        router.record_training_sample(MotionTrainingSample {
            from: "Ravenwood".into(),
            to: "TheCommons".into(),
            observed_duration_ms: 2000.0,
            arrival_error_units: 0.4,
            succeeded: true,
        });
        let updated = router.route("Ravenwood", "PetPavilion").unwrap();
        assert!(updated.total_estimated_ms < 7000.0);
    }

    #[test]
    fn test_direction_field_resolution_clamping_smoothing_and_fail_closed() {
        let opts = DirectionFieldOptions::default(); // limit=0.9, alpha=0.6, deadband=0.15
        let influences = vec![DirectionInfluence {
            name: "mob_left".into(),
            heading_rad: -core::f64::consts::PI / 2.0,
            weight: 10.0,
            confidence: 1.0,
            source: "mob_radar".into(),
        }];
        let res = DirectionField::resolve(0.0, &influences, &opts, None).unwrap();
        assert!(res.clamped);
        assert!((res.deviation_rad + 0.9).abs() < 1e-6);

        // Deadband suppresses tiny oscillation when close to previous heading
        let small = vec![DirectionInfluence {
            name: "jitter".into(),
            heading_rad: 0.5,
            weight: 0.05,
            confidence: 1.0,
            source: "reagent".into(),
        }];
        let smooth = DirectionField::resolve(0.0, &small, &opts, Some(0.0)).unwrap();
        assert!((smooth.heading_rad - 0.0).abs() < 1e-6);

        // Fail closed on non-finite or missing source
        let bad = vec![DirectionInfluence {
            name: "bad".into(),
            heading_rad: f64::NAN,
            weight: 1.0,
            confidence: 1.0,
            source: "x".into(),
        }];
        assert!(DirectionField::resolve(0.0, &bad, &opts, None).is_err());
    }

    #[test]
    fn test_episode_recorder_scorer_receipt_gate_and_ab_profile_adoption() {
        let mut reg = MovementProfileRegistry::default();
        let mut rec1 = EpisodeRecorder::start("ep-1", 1, "Ravenwood", "Fairegrounds", 100.0, 0.0);
        let res1 =
            DirectionField::resolve(0.0, &[], &DirectionFieldOptions::default(), None).unwrap();
        rec1.record_step(50.0, 0.0, &res1, 0, 50.0, 125.0, true, true);
        let unverified = rec1.clone().finish(100.0, 1, true, false);
        assert!(EpisodeScorer::score(&unverified).is_err());

        let base_ep = rec1.finish(100.0, 1, true, true);
        let base_score = EpisodeScorer::score(&base_ep).unwrap();
        assert!(base_score.receipt_verified);

        // Candidate v2 reduces recovery stops and traveled detour
        reg.register_candidate(MovementProfile {
            version: 2,
            name: "w101-tuned-v2".into(),
            ..MovementProfile::default()
        });
        let mut rec2 = EpisodeRecorder::start("ep-2", 2, "Ravenwood", "Fairegrounds", 100.0, 0.0);
        rec2.record_step(50.0, 0.0, &res1, 0, 50.0, 102.0, true, true);
        let cand_ep = rec2.finish(80.0, 0, true, true);

        let ab = reg.qualify_ab(1, 2, &[base_ep], &[cand_ep]).unwrap();
        assert!(ab.qualified);
        assert!(ab.baseline_recovery_stops > ab.candidate_recovery_stops);
        assert!(reg.adopt(2, false).is_err()); // Requires explicit owner approval
        reg.adopt(2, true).unwrap();
        assert_eq!(reg.active_version, 2);
        assert_eq!(reg.rollback().unwrap(), 1);
    }

    #[test]
    fn test_ab_qualification_rejects_safety_regression_and_reports_std_dev() {
        let mut reg = MovementProfileRegistry::default();
        reg.register_candidate(MovementProfile {
            version: 2,
            name: "w101-unsafe-v2".into(),
            ..MovementProfile::default()
        });
        let res =
            DirectionField::resolve(0.0, &[], &DirectionFieldOptions::default(), None).unwrap();

        let mut base = EpisodeRecorder::start("ep-base", 1, "Commons", "OldeTown", 100.0, 0.0);
        base.record_step(50.0, 0.0, &res, 0, 40.0, 110.0, true, true);
        let base_ep = base.finish(100.0, 0, true, true);

        // Even shorter path, but introduces a recovery stop -> must be rejected by safety floor
        let mut unsafe_cand =
            EpisodeRecorder::start("ep-unsafe", 2, "Commons", "OldeTown", 100.0, 0.0);
        unsafe_cand.record_step(50.0, 0.0, &res, 0, 40.0, 100.0, true, true);
        let cand_ep = unsafe_cand.finish(80.0, 1, true, true);

        let report = reg.qualify_ab(1, 2, &[base_ep], &[cand_ep]).unwrap();
        assert!(!report.qualified);
        assert!(report.reason.contains("safety"));
        assert!(report.baseline_std_dev.is_finite());
        assert!(report.candidate_std_dev.is_finite());
    }

    #[test]
    fn test_real_world_reliability_primitives_voter_innovation_shadow_wal_and_reconciler() {
        // 1. Aerospace dual-channel voter
        assert!(DualChannelVoter::vote("Idle", "Idle").agreed);
        let mismatch = DualChannelVoter::vote("Combat", "Idle");
        assert!(!mismatch.agreed);
        assert!(mismatch.fallback_to_visual);

        // 2. Radar/guidance kinematic innovation gate
        let mut gate = KinematicInnovationGate::default();
        assert!(gate.evaluate(0.0, 0.0, 0.0).accepted);
        assert!(gate.evaluate(25.0, 0.0, 100.0).accepted);
        let glitch = gate.evaluate(5000.0, 5000.0, 110.0);
        assert!(!glitch.accepted);

        // 3. Shadow observer
        let mut shadow = ShadowObserver::default();
        shadow.record(100.0, 0.0, 0.05);
        shadow.record(200.0, 0.0, -0.05);
        let srep = shadow.report();
        assert_eq!(srep.sample_count, 2);
        assert!(srep.aligned_ratio > 0.99);

        // 4. Flight recorder ring buffer WAL
        let mut wal = FlightRecorderBuffer::new(8);
        for i in 0..12 {
            wal.record(FlightRecorderFrame {
                sequence: 0,
                timestamp_ms: i as f64 * 50.0,
                zone: "TheCommons".into(),
                pose_xy: Some((i as f64, 0.0)),
                yaw_rad: Some(0.0),
                predicted_heading_rad: Some(0.0),
                rationale: "nominal".into(),
                recovery_phase: RecoveryPhase::ActiveRunArmed,
                sensor_agreed: true,
                action_count: 1,
                incident_tag: None,
            });
        }
        assert_eq!(wal.len(), 8);
        let dump = wal.dump_snapshot("test-fault");
        assert_eq!(dump[0].sequence, 5);
        assert_eq!(dump[0].incident_tag.as_deref(), Some("test-fault"));

        // 5. Declarative reconciler
        assert_eq!(
            DeclarativeReconciler::reconcile(
                WrapperCyclePhase::Rewards,
                WrapperCyclePhase::GamePart,
                false,
                true
            )
            .action,
            ReconcileAction::HaltSensorMismatch
        );
        assert!(
            DeclarativeReconciler::reconcile(
                WrapperCyclePhase::Rewards,
                WrapperCyclePhase::Rewards,
                true,
                true
            )
            .converged
        );

        // 6. Auto build-hash shift detection (fail closed) + TriggerBus edge triggers
        let mut mem_reg = MemoryMapRegistry::new("build-old");
        assert!(mem_reg.observe_build_hash_shift(100.0, "build-new-12fe"));
        assert!(!mem_reg.observe_build_hash_shift(120.0, "build-new-12fe")); // deduped
        assert_eq!(
            mem_reg.observed_candidate.as_ref().unwrap().review_status,
            "candidate-unreviewed"
        );
        mem_reg.accept_build_hash("build-new-12fe");
        assert!(mem_reg.observed_candidate.is_none());

        let mut bus = TriggerBus::new();
        let tree = UiTreeTelemetrySnapshot {
            timestamp_ms: 50.0,
            zone: "TheCommons".into(),
            interaction_title: Some("World Gate".into()),
            in_combat: true,
            reagent_observed: true,
            wooden_chest_observed: true,
            new_quest_available: true,
            turn_in_quest_ready: true,
            quest_guide_arrow_heading: Some(1.25),
            ..UiTreeTelemetrySnapshot::default()
        };
        bus.evaluate(
            50.0,
            "TheCommons",
            true,
            false,
            false,
            Some(0.25),
            Some(&tree),
            Some("build-new-12fe"),
        );
        let kinds: Vec<TriggerKind> = bus.recent().iter().map(|t| t.kind).collect();
        assert!(kinds.contains(&TriggerKind::BuildHashShifted));
        assert!(kinds.contains(&TriggerKind::EnteringCombat));
        assert!(kinds.contains(&TriggerKind::SensorDisagreement));
        assert!(kinds.contains(&TriggerKind::VitalsLow));
        assert!(kinds.contains(&TriggerKind::UiPromptDetected));
        assert!(kinds.contains(&TriggerKind::ReagentObserved));
        assert!(kinds.contains(&TriggerKind::WoodenChestObserved));
        assert!(kinds.contains(&TriggerKind::NewQuestAvailable));
        assert!(kinds.contains(&TriggerKind::TurnInQuestReady));
        assert!(kinds.contains(&TriggerKind::QuestGuideArrowUpdated));
        let mut observations = TriggerBus::new();
        let hud = UiTreeTelemetrySnapshot {
            quest_guide_arrow_distance: Some(208),
            quest_guide_arrow_screen_rad: Some(1.42),
            ..Default::default()
        };
        observations.evaluate(50.0, "Harbor", false, true, true, None, Some(&hud), None);
        let arrow = observations
            .recent()
            .into_iter()
            .find(|e| e.kind == TriggerKind::QuestGuideArrowUpdated)
            .unwrap();
        assert_eq!(arrow.metadata["display_distance"], "208");
        assert_eq!(arrow.metadata["screen_rad"], "1.4200");
        assert!(!arrow.metadata.contains_key("heading_rad"));
        assert_eq!(arrow.recommended_action, "ObserveQuestGuide");

        // 7. Front-end allowed by default vs per-game gated back-end interaction layer
        let generic = BackendInteractionPolicy::default();
        assert!(
            InteractionLayer::authorize(InteractionChannel::FrontendUi, &generic, false).allowed
        );
        assert!(
            !InteractionLayer::authorize(InteractionChannel::BackendMemoryRead, &generic, true)
                .allowed
        );
        let w101 = BackendInteractionPolicy::w101_exception_default();
        assert!(
            InteractionLayer::authorize(InteractionChannel::BackendMemoryRead, &w101, true).allowed
        );
        assert!(
            !InteractionLayer::authorize(InteractionChannel::BackendHook, &w101, false).allowed
        );
        assert!(
            !InteractionLayer::authorize(InteractionChannel::PacketOrBinaryInjection, &w101, true)
                .allowed
        );
    }
}
