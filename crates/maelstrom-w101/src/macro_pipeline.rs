//! `macro_pipeline`: Pure-Rust deterministic 'Read and Repeat' Macro Pipeline
//! (`tools/macro_pipeline.py` counterpart).
//!
//! Captures player demonstrations (keyboard/mouse + game telemetry), pairs each
//! input event with its nearest telemetry snapshot, distills continuous
//! movement (`W`/`A`/`S`/`D`) via 2D Ramer-Douglas-Peucker path simplification,
//! inserts interact/click/combat-gate nodes into a `maelstrom.macro-graph.v1`
//! routine graph, and steps deterministic playback against live telemetry
//! without any ambient state, I/O, or OS input dispatch.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.macro.record-compile",
        inputs: &["input-events", "telemetry"],
        outputs: &["routine-graph"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::{PI, TAU};
use serde::{Deserialize, Serialize};

/// Wire schema identifier emitted by [`macro_to_graph`].
pub const MACRO_GRAPH_SCHEMA: &str = "maelstrom.macro-graph.v1";

/// Default minimum 2D movement step (world units) accumulated while holding movement keys.
const MIN_MOVEMENT_STEP_DISTANCE: f64 = 5.0;

/// Default RDP simplification tolerance (world units) for [`MacroCompiler`].
const DEFAULT_WAYPOINT_EPSILON: f64 = 40.0;

/// Default navigation node arrival tolerance (world units) matching `tools/macro_pipeline.py`.
const DEFAULT_WAYPOINT_TOLERANCE: f64 = 45.0;

/// Conservative 2D world-unit walk speed (`<50%` of Wizard101's ~450 u/s base speed) used to
/// scale `navigate_path` timeout budgets so long straight RDP-simplified corridors do not expire
/// prematurely (`P-30`).
const CONSERVATIVE_WALK_UNITS_PER_SEC: f64 = 200.0;

/// Maximum heading error tolerance (radians) before emitting an `A` or `D` steering key.
const STEER_DEADBAND_RAD: f64 = 0.15;

/// Discrete key interaction set recognized by [`MacroCompiler::compile`] and [`MacroExecutor::tick`].
pub const INTERACTION_KEYS: &[&str] = &["X", "Space", "M", "N", "R"];

/// Movement key set recognized by [`MacroCompiler::compile`].
const MOVEMENT_KEYS: &[&str] = &["W", "A", "S", "D"];

/// Instantaneous game state captured alongside demonstration inputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    /// Capture timestamp in milliseconds.
    #[serde(alias = "TimeMs")]
    pub time_ms: f64,
    /// Player world X coordinate.
    #[serde(alias = "X")]
    pub x: f64,
    /// Player world Y coordinate.
    #[serde(alias = "Y")]
    pub y: f64,
    /// Player world Z coordinate.
    #[serde(alias = "Z")]
    pub z: f64,
    /// Player heading yaw in radians.
    #[serde(alias = "Yaw")]
    pub yaw: f64,
    /// Current zone name.
    #[serde(default, alias = "Zone")]
    pub zone: String,
    /// Whether the player is currently in combat.
    #[serde(default, alias = "InCombat")]
    pub in_combat: bool,
    /// Whether it is currently the player's combat turn.
    #[serde(default, alias = "IsMyTurn")]
    pub is_my_turn: bool,
    /// Whether a dialogue window is currently open.
    #[serde(default, alias = "DialogOpen")]
    pub dialog_open: bool,
    /// Optional active UI window name.
    #[serde(default, alias = "ActiveWindow")]
    pub active_window: Option<String>,
}

impl TelemetrySnapshot {
    /// Constructs a [`TelemetrySnapshot`] with spatial coordinates and default optional flags.
    pub fn new(time_ms: f64, x: f64, y: f64, z: f64, yaw: f64) -> Self {
        Self {
            time_ms,
            x,
            y,
            z,
            yaw,
            zone: String::new(),
            in_combat: false,
            is_my_turn: false,
            dialog_open: false,
            active_window: None,
        }
    }
}

/// Low-level observed input event from keyboard or mouse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawInputEvent {
    /// Event timestamp in milliseconds.
    #[serde(alias = "TimeMs")]
    pub time_ms: f64,
    /// Input event kind (`"key_down"`, `"key_up"`, `"click"`, `"mouse_down"`, `"mouse_move"`).
    #[serde(rename = "type", alias = "Type")]
    pub event_type: String,
    /// Key name (`"W"`, `"X"`, `"Space"`, etc.) or mouse button (`"Left"`).
    #[serde(default, alias = "Control")]
    pub control: Option<String>,
    /// Client-relative X pixel coordinate.
    #[serde(default, alias = "X")]
    pub x: Option<i32>,
    /// Client-relative Y pixel coordinate.
    #[serde(default, alias = "Y")]
    pub y: Option<i32>,
}

/// Synchronized step pairing an observed input event with its nearest telemetry snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedDemonstrationStep {
    /// Observed input event.
    pub input_event: RawInputEvent,
    /// Nearest recorded telemetry snapshot.
    pub telemetry: TelemetrySnapshot,
}

/// Simplified 3D waypoint emitted in `navigate_path` payloads.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MacroWaypoint {
    /// World X coordinate.
    pub x: f64,
    /// World Y coordinate.
    pub y: f64,
    /// World Z coordinate.
    pub z: f64,
}

/// Trigger telemetry snapshot embedded in `interact_key` payloads.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TriggerTelemetry {
    /// World X coordinate at interaction time.
    pub x: f64,
    /// World Y coordinate at interaction time.
    pub y: f64,
    /// World Z coordinate at interaction time.
    pub z: f64,
    /// Whether a dialogue UI was open at interaction time.
    pub dialog_open: bool,
}

fn default_nav_tolerance() -> f64 {
    DEFAULT_WAYPOINT_TOLERANCE
}

fn default_timeout_s() -> f64 {
    30.0
}

/// Strongly typed payload carried by a [`MacroNode`], matching `maelstrom.macro-graph.v1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MacroNodePayload {
    /// Waypoint corridor payload for `"navigate_path"` nodes.
    NavigatePath {
        /// Ordered simplified 3D waypoints.
        waypoints: Vec<MacroWaypoint>,
        /// Arrival radius in world units.
        #[serde(default = "default_nav_tolerance")]
        tolerance: f64,
    },
    /// Interaction key trigger payload for `"interact_key"` nodes.
    InteractKey {
        /// Key label (`"X"`, `"Space"`, etc.).
        key: String,
        /// Optional telemetry snapshot captured at key-down time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger_telemetry: Option<TriggerTelemetry>,
    },
    /// Combat intercept gate payload for `"combat_gate"` nodes.
    CombatGate {
        /// Whether execution resumes once combat ends.
        resume_on_peace: bool,
    },
    /// Condition wait payload for `"wait_condition"` nodes.
    WaitCondition {
        /// Condition identifier or expression.
        condition: String,
    },
    /// UI click payload for `"click_ui"` nodes.
    ClickUi {
        /// Optional client-relative X pixel coordinate.
        #[serde(default)]
        client_x: Option<i32>,
        /// Optional client-relative Y pixel coordinate.
        #[serde(default)]
        client_y: Option<i32>,
        /// Optional active UI window name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ui_window: Option<String>,
    },
}

/// Compiled step in a deterministic macro routine (`maelstrom.macro-graph.v1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacroNode {
    /// Stable sequential node identifier (`nav_001`, `interact_002`, etc.).
    pub node_id: String,
    /// Node category (`"navigate_path"`, `"interact_key"`, `"click_ui"`, `"wait_condition"`, `"combat_gate"`).
    pub kind: String,
    /// Structured node payload.
    pub payload: MacroNodePayload,
    /// Per-node timeout budget in seconds.
    #[serde(default = "default_timeout_s")]
    pub timeout_s: f64,
}

/// Top-level serialized container matching `tools/macro_pipeline.py::macro_to_dict`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacroGraph {
    /// Schema identifier (`"maelstrom.macro-graph.v1"`).
    pub schema: String,
    /// Human-readable routine title.
    pub title: String,
    /// Number of nodes in `nodes`.
    pub node_count: usize,
    /// Ordered sequence of compiled [`MacroNode`]s.
    pub nodes: Vec<MacroNode>,
}

impl MacroGraph {
    /// Consumes the graph container and returns its compiled nodes (`macro_from_dict` parity).
    pub fn into_nodes(self) -> Vec<MacroNode> {
        self.nodes
    }
}

/// Packages compiled [`MacroNode`]s into a [`MacroGraph`] (`macro_to_dict` parity).
pub fn macro_to_graph(nodes: Vec<MacroNode>, title: &str) -> MacroGraph {
    let node_count = nodes.len();
    MacroGraph {
        schema: MACRO_GRAPH_SCHEMA.to_string(),
        title: title.to_string(),
        node_count,
        nodes,
    }
}

fn perpendicular_distance_2d(pt: (f64, f64), line_start: (f64, f64), line_end: (f64, f64)) -> f64 {
    let dx = line_end.0 - line_start.0;
    let dy = line_end.1 - line_start.1;
    let line_len_sq = dx * dx + dy * dy;
    if line_len_sq < 1e-6 {
        return (pt.0 - line_start.0).hypot(pt.1 - line_start.1);
    }
    let t =
        (((pt.0 - line_start.0) * dx + (pt.1 - line_start.1) * dy) / line_len_sq).clamp(0.0, 1.0);
    let proj_x = line_start.0 + t * dx;
    let proj_y = line_start.1 + t * dy;
    (pt.0 - proj_x).hypot(pt.1 - proj_y)
}

/// Simplifies a 3D coordinate trace into essential waypoints using 2D Ramer-Douglas-Peucker.
///
/// Negative or non-finite `epsilon` is clamped to `0.0` (fail-safe exact endpoint/bend retention).
pub fn simplify_path_rdp(points: &[(f64, f64, f64)], epsilon: f64) -> Vec<(f64, f64, f64)> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let eps = if epsilon.is_finite() && epsilon >= 0.0 {
        epsilon
    } else {
        0.0
    };

    let start = (points[0].0, points[0].1);
    let end = (points[points.len() - 1].0, points[points.len() - 1].1);

    let mut max_dist = 0.0_f64;
    let mut index = 0_usize;
    for (i, pt) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let d = perpendicular_distance_2d((pt.0, pt.1), start, end);
        if d > max_dist {
            max_dist = d;
            index = i;
        }
    }

    if max_dist > eps {
        let mut left = simplify_path_rdp(&points[..=index], eps);
        let right = simplify_path_rdp(&points[index..], eps);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![points[0], points[points.len() - 1]]
    }
}

/// Records synchronized demonstrations from raw inputs and telemetry streams.
#[derive(Debug, Clone, Default)]
pub struct MacroRecorder {
    /// Recorded input events in chronological order.
    pub inputs: Vec<RawInputEvent>,
    /// Recorded telemetry snapshots in chronological order.
    pub telemetry_history: Vec<TelemetrySnapshot>,
}

impl MacroRecorder {
    /// Creates an empty [`MacroRecorder`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an observed input event.
    pub fn record_input(
        &mut self,
        time_ms: f64,
        event_type: &str,
        control: Option<&str>,
        x: Option<i32>,
        y: Option<i32>,
    ) {
        self.inputs.push(RawInputEvent {
            time_ms,
            event_type: event_type.to_string(),
            control: control.map(str::to_string),
            x,
            y,
        });
    }

    /// Appends an instantaneous [`TelemetrySnapshot`].
    pub fn record_telemetry(&mut self, snapshot: TelemetrySnapshot) {
        self.telemetry_history.push(snapshot);
    }

    /// Pairs each finite-timestamp input event with the closest telemetry snapshot in time.
    ///
    /// Returns an empty list if either stream is empty or contains non-finite timestamps.
    pub fn pair_streams(&self) -> Vec<PairedDemonstrationStep> {
        if self.inputs.is_empty() || self.telemetry_history.is_empty() {
            return Vec::new();
        }
        if self
            .telemetry_history
            .iter()
            .any(|t| !t.time_ms.is_finite())
        {
            return Vec::new();
        }

        let mut paired = Vec::with_capacity(self.inputs.len());
        let mut t_idx = 0_usize;
        let t_count = self.telemetry_history.len();

        for inp in &self.inputs {
            if !inp.time_ms.is_finite() {
                continue;
            }
            while t_idx + 1 < t_count
                && (self.telemetry_history[t_idx + 1].time_ms - inp.time_ms).abs()
                    <= (self.telemetry_history[t_idx].time_ms - inp.time_ms).abs()
            {
                t_idx += 1;
            }
            paired.push(PairedDemonstrationStep {
                input_event: inp.clone(),
                telemetry: self.telemetry_history[t_idx].clone(),
            });
        }
        paired
    }
}

/// Compiles a recorded demonstration into a deterministic [`MacroNode`] routine graph.
#[derive(Debug, Clone, Copy)]
pub struct MacroCompiler {
    /// 2D Ramer-Douglas-Peucker simplification epsilon in world units.
    pub waypoint_epsilon: f64,
}

impl Default for MacroCompiler {
    fn default() -> Self {
        Self {
            waypoint_epsilon: DEFAULT_WAYPOINT_EPSILON,
        }
    }
}

impl MacroCompiler {
    /// Creates a [`MacroCompiler`] with a custom RDP `waypoint_epsilon`.
    pub const fn new(waypoint_epsilon: f64) -> Self {
        Self { waypoint_epsilon }
    }

    /// Compiles synchronized demonstration steps into deterministic [`MacroNode`]s.
    pub fn compile(&self, paired_steps: &[PairedDemonstrationStep]) -> Vec<MacroNode> {
        if paired_steps.is_empty() {
            return Vec::new();
        }

        let mut nodes: Vec<MacroNode> = Vec::new();
        let mut node_counter = 0_usize;
        let mut next_id = |prefix: &str| -> String {
            node_counter += 1;
            format!("{prefix}_{node_counter:03}")
        };

        let mut movement_pts: Vec<(f64, f64, f64)> = Vec::new();
        let epsilon = self.waypoint_epsilon;

        let flush_movement =
            |movement_pts: &mut Vec<(f64, f64, f64)>,
             nodes: &mut Vec<MacroNode>,
             next_id: &mut dyn FnMut(&str) -> String| {
                if movement_pts.len() >= 2 {
                    let simplified = simplify_path_rdp(movement_pts, epsilon);
                    let waypoints: Vec<MacroWaypoint> = simplified
                        .into_iter()
                        .map(|(x, y, z)| MacroWaypoint {
                            x: round_n(x, 2),
                            y: round_n(y, 2),
                            z: round_n(z, 2),
                        })
                        .collect();
                    let wp_count = waypoints.len() as f64;
                    let total_dist: f64 = waypoints
                        .windows(2)
                        .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y))
                        .sum();
                    let distance_budget_s = total_dist / CONSERVATIVE_WALK_UNITS_PER_SEC + 10.0;
                    nodes.push(MacroNode {
                        node_id: next_id("nav"),
                        kind: "navigate_path".to_string(),
                        payload: MacroNodePayload::NavigatePath {
                            waypoints,
                            tolerance: DEFAULT_WAYPOINT_TOLERANCE,
                        },
                        timeout_s: round_n((wp_count * 6.0).max(distance_budget_s).max(10.0), 1),
                    });
                }
                movement_pts.clear();
            };

        for step in paired_steps {
            let inp = &step.input_event;
            let telem = &step.telemetry;

            // 1. Combat transitions break movement segments and insert one combat gate.
            if telem.in_combat {
                flush_movement(&mut movement_pts, &mut nodes, &mut next_id);
                if nodes.last().is_none_or(|n| n.kind != "combat_gate") {
                    nodes.push(MacroNode {
                        node_id: next_id("combat"),
                        kind: "combat_gate".to_string(),
                        payload: MacroNodePayload::CombatGate {
                            resume_on_peace: true,
                        },
                        timeout_s: 300.0,
                    });
                }
                continue;
            }

            // 2. Movement keys (`W`/`A`/`S`/`D`) accumulate spatial trajectory samples.
            if matches!(inp.event_type.as_str(), "key_down" | "key_up")
                && inp
                    .control
                    .as_deref()
                    .is_some_and(|c| MOVEMENT_KEYS.contains(&c))
            {
                if telem.x.is_finite() && telem.y.is_finite() && telem.z.is_finite() {
                    let pt = (telem.x, telem.y, telem.z);
                    let far_enough = movement_pts.last().is_none_or(|prev| {
                        (pt.0 - prev.0).hypot(pt.1 - prev.1) > MIN_MOVEMENT_STEP_DISTANCE
                    });
                    if far_enough {
                        movement_pts.push(pt);
                    }
                }
                continue;
            }

            // 3. Discrete interaction keys (`X`, `Space`, `M`, `N`, `R`).
            if inp.event_type == "key_down" {
                if let Some(ctrl) = inp
                    .control
                    .as_deref()
                    .filter(|c| INTERACTION_KEYS.contains(c))
                {
                    flush_movement(&mut movement_pts, &mut nodes, &mut next_id);
                    nodes.push(MacroNode {
                        node_id: next_id("interact"),
                        kind: "interact_key".to_string(),
                        payload: MacroNodePayload::InteractKey {
                            key: ctrl.to_string(),
                            trigger_telemetry: Some(TriggerTelemetry {
                                x: round_n(telem.x, 2),
                                y: round_n(telem.y, 2),
                                z: round_n(telem.z, 2),
                                dialog_open: telem.dialog_open,
                            }),
                        },
                        timeout_s: 5.0,
                    });
                    continue;
                }
            }

            // 4. UI mouse click events.
            if inp.event_type == "click"
                || (inp.event_type == "mouse_down" && inp.control.as_deref() == Some("Left"))
            {
                flush_movement(&mut movement_pts, &mut nodes, &mut next_id);
                nodes.push(MacroNode {
                    node_id: next_id("click"),
                    kind: "click_ui".to_string(),
                    payload: MacroNodePayload::ClickUi {
                        client_x: inp.x,
                        client_y: inp.y,
                        ui_window: telem.active_window.clone(),
                    },
                    timeout_s: 5.0,
                });
            }
        }

        flush_movement(&mut movement_pts, &mut nodes, &mut next_id);
        nodes
    }
}

/// Pure action intent returned by [`MacroExecutor::tick`] without touching OS input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action")]
pub enum MacroTickAction {
    /// All compiled nodes have finished executing.
    #[serde(rename = "IDLE")]
    IdleFinished,
    /// Execution is currently paused at a `combat_gate` node while in combat.
    #[serde(rename = "DELEGATE_COMBAT")]
    DelegateCombat {
        /// Combat routine identifier (`"combat-turn-decision"`).
        routine: String,
        /// Active `combat_gate` node ID.
        node_id: String,
    },
    /// Combat ended cleanly at a `combat_gate` node; advancing to the next node.
    #[serde(rename = "RESUME_MACRO")]
    ResumeMacro,
    /// Unexpected combat began during a non-combat node; pausing progression.
    #[serde(rename = "INTERCEPT_COMBAT")]
    InterceptCombat {
        /// Combat routine identifier (`"combat-turn-decision"`).
        routine: String,
    },
    /// Current `navigate_path` corridor completed.
    #[serde(rename = "PATH_COMPLETE")]
    PathComplete,
    /// Steer toward the active waypoint along a `navigate_path` node.
    #[serde(rename = "STEER_WALK")]
    SteerWalk {
        /// Active `navigate_path` node ID.
        node_id: String,
        /// Current target waypoint.
        target_waypoint: MacroWaypoint,
        /// Distance to `target_waypoint` rounded to 1 decimal place.
        distance: f64,
        /// Signed heading error in degrees rounded to 1 decimal place.
        heading_err_deg: f64,
        /// Steering keys to hold (`["W"]` optionally plus `"A"` or `"D"`).
        keys: Vec<String>,
    },
    /// Discrete interaction keypress proposal from an `interact_key` node.
    #[serde(rename = "SEND_KEY")]
    SendKey {
        /// Completed `interact_key` node ID.
        node_id: String,
        /// Key label (`"X"`, etc.).
        key: String,
        /// Nominal tap duration in milliseconds (`100`).
        duration_ms: u32,
    },
    /// Discrete UI click proposal from a `click_ui` node.
    #[serde(rename = "SEND_CLICK")]
    SendClick {
        /// Completed `click_ui` node ID.
        node_id: String,
        /// Client-relative X pixel coordinate.
        x: i32,
        /// Client-relative Y pixel coordinate.
        y: i32,
        /// Optional expected active UI window name.
        ui_window: Option<String>,
    },
    /// Active node exceeded its configured `timeout_s` budget without completing.
    #[serde(rename = "TIMED_OUT")]
    TimedOut {
        /// Node ID whose timeout elapsed.
        node_id: String,
        /// Elapsed milliseconds since the node became active.
        elapsed_ms: f64,
        /// Configured timeout budget in seconds.
        timeout_s: f64,
    },
    /// Node kind/payload combination is unrecognized or telemetry is non-finite (fail closed).
    #[serde(rename = "UNKNOWN")]
    Unknown {
        /// Node ID that halted execution.
        node_id: String,
    },
}

/// Executes a compiled macro routine step-by-step deterministically without side effects.
#[derive(Debug, Clone)]
pub struct MacroExecutor {
    nodes: Vec<MacroNode>,
    current_index: usize,
    active_path_index: usize,
    node_started_ms: Option<f64>,
    /// First tick of the unexpected fight that is holding the active node's clock.
    paused_ms: Option<f64>,
}

impl MacroExecutor {
    /// Creates a [`MacroExecutor`] positioned at node `0`.
    pub fn new(nodes: Vec<MacroNode>) -> Self {
        Self {
            nodes,
            current_index: 0,
            active_path_index: 0,
            node_started_ms: None,
            paused_ms: None,
        }
    }

    fn advance_node(&mut self) {
        self.current_index += 1;
        self.active_path_index = 0;
        self.node_started_ms = None;
        self.paused_ms = None;
    }

    /// Returns `true` when every node in the routine has completed.
    pub fn is_finished(&self) -> bool {
        self.current_index >= self.nodes.len()
    }

    /// Returns a reference to the current node, or `None` once finished.
    pub fn current_node(&self) -> Option<&MacroNode> {
        self.nodes.get(self.current_index)
    }

    /// Evaluates one deterministic playback tick against live `telemetry`.
    pub fn tick(&mut self, telemetry: &TelemetrySnapshot) -> MacroTickAction {
        let Some(node) = self.nodes.get(self.current_index).cloned() else {
            return MacroTickAction::IdleFinished;
        };

        // Unexpected combat outranks the node's budget and any damage to it, and the fight does not
        // spend the budget. A combat gate is left to its own budget, which bounds the fight.
        if telemetry.in_combat && node.kind != "combat_gate" {
            if self.node_started_ms.is_some() && telemetry.time_ms.is_finite() {
                self.paused_ms.get_or_insert(telemetry.time_ms);
            }
            return MacroTickAction::InterceptCombat {
                routine: "combat-turn-decision".to_string(),
            };
        }

        if !telemetry.time_ms.is_finite() || !node.timeout_s.is_finite() || node.timeout_s <= 0.0 {
            return MacroTickAction::Unknown {
                node_id: node.node_id,
            };
        }
        if let (Some(paused), Some(start)) = (self.paused_ms.take(), self.node_started_ms.as_mut())
        {
            *start += (telemetry.time_ms - paused).max(0.0);
        }
        let start_ms = *self.node_started_ms.get_or_insert(telemetry.time_ms);
        if telemetry.time_ms < start_ms {
            return MacroTickAction::Unknown {
                node_id: node.node_id,
            };
        }
        let elapsed_ms = telemetry.time_ms - start_ms;
        if elapsed_ms > node.timeout_s * 1000.0 {
            return MacroTickAction::TimedOut {
                node_id: node.node_id,
                elapsed_ms: round_n(elapsed_ms, 1),
                timeout_s: node.timeout_s,
            };
        }

        // 1. Combat Gate Intercept
        if node.kind == "combat_gate" {
            if telemetry.in_combat {
                return MacroTickAction::DelegateCombat {
                    routine: "combat-turn-decision".to_string(),
                    node_id: node.node_id,
                };
            }
            self.advance_node();
            return MacroTickAction::ResumeMacro;
        }

        // 2. Navigation Node (Waypoint corridor)
        if node.kind == "navigate_path" {
            let MacroNodePayload::NavigatePath {
                waypoints,
                tolerance,
            } = &node.payload
            else {
                return MacroTickAction::Unknown {
                    node_id: node.node_id,
                };
            };

            if !telemetry.x.is_finite()
                || !telemetry.y.is_finite()
                || !telemetry.yaw.is_finite()
                || !tolerance.is_finite()
            {
                return MacroTickAction::Unknown {
                    node_id: node.node_id,
                };
            }

            if self.active_path_index >= waypoints.len() {
                self.advance_node();
                return MacroTickAction::PathComplete;
            }

            let mut target = waypoints[self.active_path_index];
            if !target.x.is_finite() || !target.y.is_finite() {
                return MacroTickAction::Unknown {
                    node_id: node.node_id,
                };
            }
            let mut dist = (telemetry.x - target.x).hypot(telemetry.y - target.y);

            if dist <= *tolerance {
                self.active_path_index += 1;
                if self.active_path_index >= waypoints.len() {
                    self.advance_node();
                    return MacroTickAction::PathComplete;
                }
                // Reaching an intermediate waypoint proves forward progress; reset leg clock (`P-30`).
                self.node_started_ms = Some(telemetry.time_ms);
                target = waypoints[self.active_path_index];
                if !target.x.is_finite() || !target.y.is_finite() {
                    return MacroTickAction::Unknown {
                        node_id: node.node_id,
                    };
                }
                dist = (telemetry.x - target.x).hypot(telemetry.y - target.y);
            }

            let target_bearing = (target.y - telemetry.y).atan2(target.x - telemetry.x);
            let heading_err = wrap_angle_pi(target_bearing - telemetry.yaw);

            let mut keys = vec!["W".to_string()];
            if heading_err > STEER_DEADBAND_RAD {
                keys.push("A".to_string());
            } else if heading_err < -STEER_DEADBAND_RAD {
                keys.push("D".to_string());
            }

            return MacroTickAction::SteerWalk {
                node_id: node.node_id,
                target_waypoint: target,
                distance: round_n(dist, 1),
                heading_err_deg: round_n(heading_err.to_degrees(), 1),
                keys,
            };
        }

        // 3 and 4. Interact key and click. A damaged payload deserializes as `ClickUi` (every field
        // optional), so each kind acts only on its own complete payload and interact keys must belong
        // to `INTERACTION_KEYS`: never a substitute key, never an unlisted key, never a click at (0, 0).
        match (node.kind.as_str(), node.payload) {
            ("interact_key", MacroNodePayload::InteractKey { key, .. })
                if INTERACTION_KEYS.contains(&key.as_str()) =>
            {
                self.advance_node();
                MacroTickAction::SendKey {
                    node_id: node.node_id,
                    key,
                    duration_ms: 100,
                }
            }
            (
                "click_ui",
                MacroNodePayload::ClickUi {
                    client_x: Some(x),
                    client_y: Some(y),
                    ui_window,
                },
            ) => {
                self.advance_node();
                MacroTickAction::SendClick {
                    node_id: node.node_id,
                    x,
                    y,
                    ui_window,
                }
            }
            _ => MacroTickAction::Unknown {
                node_id: node.node_id,
            },
        }
    }
}

/// Wraps an angle in radians into `(-PI, PI]` in O(1) arithmetic (never loops on huge inputs).
fn wrap_angle_pi(angle: f64) -> f64 {
    let mut wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped <= -PI {
        wrapped += TAU;
    }
    wrapped
}

fn round_n(value: f64, decimals: i32) -> f64 {
    let scale = match decimals {
        1 => 10.0,
        2 => 100.0,
        _ => return value.round(),
    };
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplify_path_rdp_collapses_collinear_points_and_keeps_corners() {
        let straight: Vec<_> = (0..5).map(|i| ((i * 10) as f64, 0.0, 0.0)).collect();
        let simplified = simplify_path_rdp(&straight, 10.0);
        assert_eq!(simplified, vec![(0.0, 0.0, 0.0), (40.0, 0.0, 0.0)]);

        let corner = vec![
            (0.0, 0.0, 0.0),
            (50.0, 0.0, 0.0),
            (100.0, 0.0, 0.0),
            (100.0, 50.0, 0.0),
            (100.0, 100.0, 0.0),
        ];
        let simplified_corner = simplify_path_rdp(&corner, 20.0);
        assert_eq!(simplified_corner.len(), 3);
        assert_eq!(simplified_corner[1], (100.0, 0.0, 0.0));

        // Negative or non-finite epsilon clamps cleanly without panicking.
        assert_eq!(simplify_path_rdp(&straight, f64::NAN).len(), 2);
    }

    #[test]
    fn recorder_pairs_each_input_with_nearest_telemetry_snapshot() {
        let mut recorder = MacroRecorder::new();
        for t in (0..300).step_by(50) {
            recorder.record_telemetry(TelemetrySnapshot::new(t as f64, t as f64, 0.0, 0.0, 0.0));
        }

        recorder.record_input(108.0, "key_down", Some("W"), None, None);
        recorder.record_input(240.0, "key_down", Some("X"), None, None);

        let paired = recorder.pair_streams();
        assert_eq!(paired.len(), 2);
        assert_eq!(paired[0].input_event.control.as_deref(), Some("W"));
        assert_eq!(paired[0].telemetry.time_ms, 100.0);
        assert_eq!(paired[1].input_event.control.as_deref(), Some("X"));
        assert_eq!(paired[1].telemetry.time_ms, 250.0);
    }

    #[test]
    fn compiler_synthesizes_navigation_interact_click_and_combat_gate_nodes() {
        let mut recorder = MacroRecorder::new();
        recorder.record_telemetry(TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0));
        recorder.record_input(10.0, "key_down", Some("W"), None, None);

        recorder.record_telemetry(TelemetrySnapshot::new(100.0, 50.0, 0.0, 0.0, 0.0));
        recorder.record_input(110.0, "key_down", Some("W"), None, None);

        recorder.record_telemetry(TelemetrySnapshot::new(200.0, 100.0, 50.0, 0.0, 0.5));
        recorder.record_input(210.0, "key_down", Some("W"), None, None);

        let mut interact_snap = TelemetrySnapshot::new(300.0, 100.0, 50.0, 0.0, 0.5);
        interact_snap.dialog_open = true;
        recorder.record_telemetry(interact_snap);
        recorder.record_input(310.0, "key_down", Some("X"), None, None);

        let mut click_snap = TelemetrySnapshot::new(400.0, 100.0, 50.0, 0.0, 0.5);
        click_snap.dialog_open = true;
        click_snap.active_window = Some("wndDialogMain".to_string());
        recorder.record_telemetry(click_snap);
        recorder.record_input(410.0, "click", Some("Left"), Some(540), Some(680));

        let paired = recorder.pair_streams();
        let compiler = MacroCompiler::new(10.0);
        let nodes = compiler.compile(&paired);

        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].kind, "navigate_path");
        match &nodes[0].payload {
            MacroNodePayload::NavigatePath { waypoints, .. } => assert!(waypoints.len() >= 2),
            other => panic!("expected NavigatePath payload, got {other:?}"),
        }

        assert_eq!(nodes[1].kind, "interact_key");
        match &nodes[1].payload {
            MacroNodePayload::InteractKey { key, .. } => assert_eq!(key, "X"),
            other => panic!("expected InteractKey payload, got {other:?}"),
        }

        assert_eq!(nodes[2].kind, "click_ui");
        assert_eq!(
            nodes[2].payload,
            MacroNodePayload::ClickUi {
                client_x: Some(540),
                client_y: Some(680),
                ui_window: Some("wndDialogMain".to_string()),
            }
        );

        // Combat transitions emit exactly one deduplicated combat_gate.
        let mut combat_rec = MacroRecorder::new();
        combat_rec.record_telemetry(TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0));
        combat_rec.record_input(10.0, "key_down", Some("W"), None, None);
        let mut in_combat = TelemetrySnapshot::new(100.0, 10.0, 0.0, 0.0, 0.0);
        in_combat.in_combat = true;
        combat_rec.record_telemetry(in_combat);
        combat_rec.record_input(110.0, "key_down", Some("W"), None, None);
        let combat_nodes = MacroCompiler::default().compile(&combat_rec.pair_streams());
        assert_eq!(
            combat_nodes
                .iter()
                .filter(|n| n.kind == "combat_gate")
                .count(),
            1
        );
    }

    #[test]
    fn executor_playback_and_combat_interception_match_python_contract() {
        let nodes = vec![
            MacroNode {
                node_id: "nav_001".to_string(),
                kind: "navigate_path".to_string(),
                payload: MacroNodePayload::NavigatePath {
                    waypoints: vec![MacroWaypoint {
                        x: 100.0,
                        y: 0.0,
                        z: 0.0,
                    }],
                    tolerance: 10.0,
                },
                timeout_s: 30.0,
            },
            MacroNode {
                node_id: "interact_002".to_string(),
                kind: "interact_key".to_string(),
                payload: MacroNodePayload::InteractKey {
                    key: "X".to_string(),
                    trigger_telemetry: None,
                },
                timeout_s: 5.0,
            },
            MacroNode {
                node_id: "click_003".to_string(),
                kind: "click_ui".to_string(),
                payload: MacroNodePayload::ClickUi {
                    client_x: Some(500),
                    client_y: Some(600),
                    ui_window: Some("dialog".to_string()),
                },
                timeout_s: 5.0,
            },
        ];

        let mut executor = MacroExecutor::new(nodes.clone());
        let res1 = executor.tick(&TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0));
        assert_eq!(
            res1,
            MacroTickAction::SteerWalk {
                node_id: "nav_001".to_string(),
                target_waypoint: MacroWaypoint {
                    x: 100.0,
                    y: 0.0,
                    z: 0.0
                },
                distance: 100.0,
                heading_err_deg: 0.0,
                keys: vec!["W".to_string()],
            }
        );

        assert_eq!(
            executor.tick(&TelemetrySnapshot::new(1000.0, 98.0, 0.0, 0.0, 0.0)),
            MacroTickAction::PathComplete
        );
        assert_eq!(
            executor.tick(&TelemetrySnapshot::new(1100.0, 98.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SendKey {
                node_id: "interact_002".to_string(),
                key: "X".to_string(),
                duration_ms: 100,
            }
        );
        assert_eq!(
            executor.tick(&TelemetrySnapshot::new(1200.0, 98.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SendClick {
                node_id: "click_003".to_string(),
                x: 500,
                y: 600,
                ui_window: Some("dialog".to_string()),
            }
        );
        assert_eq!(
            executor.tick(&TelemetrySnapshot::new(1300.0, 98.0, 0.0, 0.0, 0.0)),
            MacroTickAction::IdleFinished
        );
        assert!(executor.is_finished());

        // Unexpected combat interrupts without advancing, and non-finite yaw fails closed.
        let mut combat_exec = MacroExecutor::new(nodes);
        let mut snap_combat = TelemetrySnapshot::new(0.0, 10.0, 0.0, 0.0, 0.0);
        snap_combat.in_combat = true;
        assert_eq!(
            combat_exec.tick(&snap_combat),
            MacroTickAction::InterceptCombat {
                routine: "combat-turn-decision".to_string(),
            }
        );
        assert!(matches!(
            combat_exec.tick(&TelemetrySnapshot::new(1.0, 0.0, 0.0, 0.0, f64::NAN)),
            MacroTickAction::Unknown { .. }
        ));
    }

    #[test]
    fn damaged_or_incomplete_payloads_never_become_input() {
        // The first lacks `dialog_open`, so its payload parses as an empty `ClickUi`.
        for text in [
            r#"{"node_id":"a","kind":"interact_key","payload":{"key":"M","trigger_telemetry":{"x":0,"y":0,"z":0}}}"#,
            r#"{"node_id":"b","kind":"click_ui","payload":{"client_x":5}}"#,
            r#"{"node_id":"c","kind":"click_ui","payload":{}}"#,
        ] {
            let node: MacroNode = serde_json::from_str(text).unwrap();
            let mut exec = MacroExecutor::new(vec![node]);
            let action = exec.tick(&TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0));
            assert!(
                matches!(action, MacroTickAction::Unknown { .. }),
                "{text} gave {action:?}"
            );
            assert!(!exec.is_finished());
        }
    }

    #[test]
    fn unexpected_combat_outranks_the_node_budget_and_does_not_spend_it() {
        let mut exec = MacroExecutor::new(vec![MacroNode {
            node_id: "nav_1".to_string(),
            kind: "navigate_path".to_string(),
            payload: MacroNodePayload::NavigatePath {
                waypoints: vec![MacroWaypoint {
                    x: 500.0,
                    y: 0.0,
                    z: 0.0,
                }],
                tolerance: 10.0,
            },
            timeout_s: 2.0,
        }]);
        let at = |time_ms: f64, in_combat: bool| {
            let mut telemetry = TelemetrySnapshot::new(time_ms, 0.0, 0.0, 0.0, 0.0);
            telemetry.in_combat = in_combat;
            telemetry
        };
        let walks = |action: MacroTickAction| matches!(action, MacroTickAction::SteerWalk { .. });
        let fights =
            |action: MacroTickAction| matches!(action, MacroTickAction::InterceptCombat { .. });
        assert!(walks(exec.tick(&at(0.0, false))));
        assert!(fights(exec.tick(&at(500.0, true))));
        assert!(fights(exec.tick(&at(60_000.0, true))));
        // 500 ms of the 2 s budget are spent, however long the fight lasted.
        assert!(walks(exec.tick(&at(60_000.0, false))));
        assert!(walks(exec.tick(&at(61_500.0, false))));
        assert!(matches!(
            exec.tick(&at(61_600.0, false)),
            MacroTickAction::TimedOut { .. }
        ));
        // A node that has already expired still reports combat.
        assert!(fights(exec.tick(&at(62_000.0, true))));
    }

    #[test]
    fn timeout_is_enforced_reset_across_nodes_and_unlisted_keys_are_refused() {
        let nodes = vec![
            MacroNode {
                node_id: "nav_1".to_string(),
                kind: "navigate_path".to_string(),
                payload: MacroNodePayload::NavigatePath {
                    waypoints: vec![MacroWaypoint {
                        x: 500.0,
                        y: 0.0,
                        z: 0.0,
                    }],
                    tolerance: 10.0,
                },
                timeout_s: 2.0,
            },
            MacroNode {
                node_id: "interact_1".to_string(),
                kind: "interact_key".to_string(),
                payload: MacroNodePayload::InteractKey {
                    key: "X".to_string(),
                    trigger_telemetry: None,
                },
                timeout_s: 1.0,
            },
        ];

        // Expiry emits TimedOut without advancing.
        let mut timeout_exec = MacroExecutor::new(nodes.clone());
        assert!(matches!(
            timeout_exec.tick(&TelemetrySnapshot::new(1000.0, 0.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SteerWalk { .. }
        ));
        assert_eq!(
            timeout_exec.tick(&TelemetrySnapshot::new(3500.0, 0.0, 0.0, 0.0, 0.0)),
            MacroTickAction::TimedOut {
                node_id: "nav_1".to_string(),
                elapsed_ms: 2500.0,
                timeout_s: 2.0,
            }
        );
        assert_eq!(
            timeout_exec.current_node().map(|n| n.node_id.as_str()),
            Some("nav_1")
        );

        // Completing nav_1 resets node_started_ms so interact_1 gets a fresh 1s window.
        let mut reset_exec = MacroExecutor::new(nodes);
        assert_eq!(
            reset_exec.tick(&TelemetrySnapshot::new(1000.0, 500.0, 0.0, 0.0, 0.0)),
            MacroTickAction::PathComplete
        );
        assert_eq!(
            reset_exec.tick(&TelemetrySnapshot::new(5000.0, 500.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SendKey {
                node_id: "interact_1".to_string(),
                key: "X".to_string(),
                duration_ms: 100,
            }
        );

        // Unlisted interact_key returns Unknown without advancing.
        let bad_key = MacroNode {
            node_id: "bad_key".to_string(),
            kind: "interact_key".to_string(),
            payload: MacroNodePayload::InteractKey {
                key: "ALT_F4".to_string(),
                trigger_telemetry: None,
            },
            timeout_s: 5.0,
        };
        let mut key_exec = MacroExecutor::new(vec![bad_key]);
        assert_eq!(
            key_exec.tick(&TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0)),
            MacroTickAction::Unknown {
                node_id: "bad_key".to_string(),
            }
        );
        assert!(!key_exec.is_finished());
    }

    #[test]
    fn macro_graph_v1_json_roundtrips_and_wraps_huge_yaw() {
        let nodes = vec![
            MacroNode {
                node_id: "n1".to_string(),
                kind: "navigate_path".to_string(),
                payload: MacroNodePayload::NavigatePath {
                    waypoints: vec![MacroWaypoint {
                        x: 1.0,
                        y: 2.0,
                        z: 0.0,
                    }],
                    tolerance: 45.0,
                },
                timeout_s: 30.0,
            },
            MacroNode {
                node_id: "n2".to_string(),
                kind: "interact_key".to_string(),
                payload: MacroNodePayload::InteractKey {
                    key: "X".to_string(),
                    trigger_telemetry: None,
                },
                timeout_s: 5.0,
            },
            MacroNode {
                node_id: "n3".to_string(),
                kind: "click_ui".to_string(),
                payload: MacroNodePayload::ClickUi {
                    client_x: Some(100),
                    client_y: Some(200),
                    ui_window: Some("dialog".to_string()),
                },
                timeout_s: 5.0,
            },
            MacroNode {
                node_id: "n4".to_string(),
                kind: "combat_gate".to_string(),
                payload: MacroNodePayload::CombatGate {
                    resume_on_peace: true,
                },
                timeout_s: 300.0,
            },
        ];

        let graph = macro_to_graph(nodes.clone(), "test-macro");
        let json = serde_json::to_string(&graph).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["schema"], MACRO_GRAPH_SCHEMA);
        assert_eq!(parsed["title"], "test-macro");
        assert_eq!(parsed["node_count"], 4);

        let restored: MacroGraph = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.into_nodes(), nodes);

        // Huge yaw wraps in O(1) without hanging.
        let mut exec = MacroExecutor::new(vec![nodes[0].clone()]);
        match exec.tick(&TelemetrySnapshot::new(0.0, 200.0, 0.0, 0.0, 1e12 * TAU)) {
            MacroTickAction::SteerWalk {
                heading_err_deg, ..
            } => {
                assert!(heading_err_deg.abs() <= 180.0);
            }
            other => panic!("expected SteerWalk, got {other:?}"),
        }
    }

    #[test]
    fn long_straight_corridor_gets_distance_scaled_budget_and_waypoint_progress_resets_timer() {
        // 6,000 world units along a straight X corridor simplifies to 2 RDP endpoints; budget must
        // scale with distance (> 35s) instead of clamping at 2 * 6 = 12s (`P-30`).
        let steps = vec![
            PairedDemonstrationStep {
                input_event: RawInputEvent {
                    time_ms: 0.0,
                    event_type: "key_down".into(),
                    control: Some("W".into()),
                    x: None,
                    y: None,
                },
                telemetry: TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0),
            },
            PairedDemonstrationStep {
                input_event: RawInputEvent {
                    time_ms: 5_000.0,
                    event_type: "key_up".into(),
                    control: Some("W".into()),
                    x: None,
                    y: None,
                },
                telemetry: TelemetrySnapshot::new(5_000.0, 3_000.0, 0.0, 0.0, 0.0),
            },
            PairedDemonstrationStep {
                input_event: RawInputEvent {
                    time_ms: 10_000.0,
                    event_type: "key_up".into(),
                    control: Some("W".into()),
                    x: None,
                    y: None,
                },
                telemetry: TelemetrySnapshot::new(10_000.0, 6_000.0, 0.0, 0.0, 0.0),
            },
        ];
        let compiled = MacroCompiler::default().compile(&steps);
        assert_eq!(compiled.len(), 1);
        assert!(
            compiled[0].timeout_s >= 40.0,
            "expected distance-scaled timeout >= 40s, got {}",
            compiled[0].timeout_s
        );

        // Reaching waypoint 0 at t = 1_800 ms on a 2.0 s per-leg budget resets the clock for leg 1.
        let mut exec = MacroExecutor::new(vec![MacroNode {
            node_id: "nav_multi".into(),
            kind: "navigate_path".into(),
            payload: MacroNodePayload::NavigatePath {
                waypoints: vec![
                    MacroWaypoint {
                        x: 100.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    MacroWaypoint {
                        x: 400.0,
                        y: 0.0,
                        z: 0.0,
                    },
                ],
                tolerance: 20.0,
            },
            timeout_s: 2.0,
        }]);
        assert!(matches!(
            exec.tick(&TelemetrySnapshot::new(0.0, 0.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SteerWalk { .. }
        ));
        assert!(matches!(
            exec.tick(&TelemetrySnapshot::new(1_800.0, 100.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SteerWalk { .. }
        ));
        // At t = 3_200 ms (1.4 s after waypoint 0), leg 1 is still within its fresh 2.0 s window.
        assert!(matches!(
            exec.tick(&TelemetrySnapshot::new(3_200.0, 250.0, 0.0, 0.0, 0.0)),
            MacroTickAction::SteerWalk { .. }
        ));
    }
}
