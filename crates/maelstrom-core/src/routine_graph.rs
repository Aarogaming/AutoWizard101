//! `routine_graph`: Shared, data-driven transition runner, receipt-aware action proposer,
//! and offline rehearsal engine.
//!
//! # Architectural Contract (`docs/ROUTINE_GRAPHS.md`)
//! 1. Data-Driven Transitions: Pure state machine whose nodes and edges are defined by JSON.
//! 2. Proposal-Receipt-Outcome Sequence:
//!    - Step 1: Observe a fresh, verified scene for the bound target and context.
//!    - Step 2: Propose an action with a unique per-run proposal ID.
//!    - Step 3: Accept a matching dispatch receipt only if input was released.
//!    - Step 4: Require a newer frame showing the declared outcome before advancing.
//! 3. Outcome Binding Contract: When an edge specifies `requires_outcome_binding = true`,
//!    a newer frame must specifically name the pending proposal ID in `outcome_for_proposal_id`.
//! 4. Safety & Boundary Invariants:
//!    - User activity (`user_active`) or cancellation (`cancelled`) immediately stops execution.
//!    - Deadlines (`timeout_ms`) are strictly enforced for individual edges and the overall graph.
//!    - No execution scripts or delegates: graphs define versioned data and action IDs only.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.routines.graph-runner",
        inputs: &["routine-graph", "observations"],
        outputs: &["decisions", "receipts"],
        subscribes: &[crate::data_service::DataTopic::Intent, crate::data_service::DataTopic::Actions],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use serde::{Deserialize, Serialize};

/// Error types emitted during routine validation or runner execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutineError {
    InvalidData(String),
    UnregisteredAction(String),
    MissingNode(String),
    UnreachableNode(String),
    ExceedsSizeLimit(usize),
}

impl fmt::Display for RoutineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidData(msg) => write!(f, "Invalid routine data: {msg}"),
            Self::UnregisteredAction(msg) => write!(f, "Unregistered routine action: {msg}"),
            Self::MissingNode(msg) => write!(f, "Missing routine node: {msg}"),
            Self::UnreachableNode(msg) => write!(f, "Unreachable routine node: {msg}"),
            Self::ExceedsSizeLimit(size) => {
                write!(
                    f,
                    "Routine JSON length ({size} bytes) exceeds limit (65536 bytes)"
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for RoutineError {}

/// Scene-triggered transition edge between routine nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineEdge {
    pub id: String,
    pub scene: String,
    pub action_id: String,
    pub expected_scenes: Vec<String>,
    pub next_node: String,
    pub timeout_ms: f64,
    #[serde(default)]
    pub requires_control: bool,
    #[serde(default)]
    pub requires_outcome_binding: bool,
}

/// A node within the routine state graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineNode {
    pub id: String,
    #[serde(default)]
    pub edges: Vec<RoutineEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete_scene: Option<String>,
}

/// Versioned routine graph specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineGraph {
    pub schema_version: i32,
    pub id: String,
    pub game_id: String,
    pub start_node: String,
    pub timeout_ms: f64,
    pub max_actions: usize,
    #[serde(default)]
    pub pause_scenes: Vec<String>,
    pub nodes: Vec<RoutineNode>,
    #[serde(default)]
    pub observation_only: bool,
}

impl RoutineGraph {
    pub const MAX_JSON_BYTES: usize = 65_536;
    pub const MAX_TIMEOUT_MS: f64 = 300_000.0; // 5 minutes max budget

    /// Deserializes and validates a routine graph from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, RoutineError> {
        if json.len() > Self::MAX_JSON_BYTES {
            return Err(RoutineError::ExceedsSizeLimit(json.len()));
        }

        let graph: RoutineGraph = serde_json::from_str(json)
            .map_err(|e| RoutineError::InvalidData(format!("JSON parse error: {e}")))?;

        graph.validate()?;
        Ok(graph)
    }

    /// Serializes this routine graph to a JSON string.
    pub fn to_json(&self) -> Result<String, RoutineError> {
        serde_json::to_string(self)
            .map_err(|e| RoutineError::InvalidData(format!("JSON serialization error: {e}")))
    }

    /// Validates graph structure, budgets, naming rules, and reachability invariants.
    pub fn validate(&self) -> Result<(), RoutineError> {
        fn is_valid_name(s: &str) -> bool {
            !s.trim().is_empty()
                && s.len() <= 128
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        }

        fn is_valid_budget(v: f64) -> bool {
            v.is_finite() && v > 0.0 && v <= RoutineGraph::MAX_TIMEOUT_MS
        }

        if self.schema_version != 1 {
            return Err(RoutineError::InvalidData(format!(
                "Unsupported schema_version: expected 1, got {}",
                self.schema_version
            )));
        }

        if !is_valid_name(&self.id)
            || !is_valid_name(&self.game_id)
            || !is_valid_name(&self.start_node)
        {
            return Err(RoutineError::InvalidData(
                "Invalid routine id, game_id, or start_node format".into(),
            ));
        }

        if self.observation_only {
            if self.timeout_ms != 0.0 || self.max_actions != 0 {
                return Err(RoutineError::InvalidData(
                    "Observation-only routine requires timeout_ms=0 and max_actions=0".into(),
                ));
            }
            if self.nodes.len() != 1
                || !self.nodes[0].edges.is_empty()
                || self.nodes[0].complete_scene.is_none()
            {
                return Err(RoutineError::InvalidData(
                    "Observation-only routine requires one terminal node with zero edges".into(),
                ));
            }
        } else {
            if !is_valid_budget(self.timeout_ms) {
                return Err(RoutineError::InvalidData(format!(
                    "Invalid timeout_ms: {} ms (must be finite, 0 < v <= 300000)",
                    self.timeout_ms
                )));
            }

            if self.max_actions < 1 || self.max_actions > 10_000 {
                return Err(RoutineError::InvalidData(format!(
                    "Invalid max_actions: {} (must be 1..=10000)",
                    self.max_actions
                )));
            }
        }

        if self.pause_scenes.len() > 16 || self.pause_scenes.iter().any(|s| !is_valid_name(s)) {
            return Err(RoutineError::InvalidData(
                "Invalid pause_scenes (exceeds 16 items or contains invalid character)".into(),
            ));
        }

        if self.nodes.is_empty() || self.nodes.len() > 128 {
            return Err(RoutineError::InvalidData(format!(
                "Invalid node count: {} (must be 1..=128)",
                self.nodes.len()
            )));
        }

        let mut node_map = BTreeMap::new();
        let mut edge_ids = Vec::new();

        for node in &self.nodes {
            if !is_valid_name(&node.id) {
                return Err(RoutineError::InvalidData(format!(
                    "Invalid node id: {}",
                    node.id
                )));
            }
            if node_map.insert(node.id.clone(), node).is_some() {
                return Err(RoutineError::InvalidData(format!(
                    "Duplicate node id: {}",
                    node.id
                )));
            }
            if node.edges.len() > 32 {
                return Err(RoutineError::InvalidData(format!(
                    "Node {} has too many edges ({})",
                    node.id,
                    node.edges.len()
                )));
            }
            if let Some(ref comp) = node.complete_scene {
                if !is_valid_name(comp) {
                    return Err(RoutineError::InvalidData(format!(
                        "Invalid complete_scene in node {}: {}",
                        node.id, comp
                    )));
                }
                if self.pause_scenes.contains(comp) {
                    return Err(RoutineError::InvalidData(format!(
                        "Complete scene '{}' in node {} cannot be in pause_scenes",
                        comp, node.id
                    )));
                }
            } else if node.edges.is_empty() {
                return Err(RoutineError::InvalidData(format!(
                    "Dead-end node {} has no edges and no complete_scene",
                    node.id
                )));
            }

            let mut trigger_scenes = Vec::new();
            for edge in &node.edges {
                if !is_valid_name(&edge.id) {
                    return Err(RoutineError::InvalidData(format!(
                        "Invalid edge id: {}",
                        edge.id
                    )));
                }
                if edge_ids.contains(&edge.id) {
                    return Err(RoutineError::InvalidData(format!(
                        "Duplicate edge id: {}",
                        edge.id
                    )));
                }
                edge_ids.push(edge.id.clone());

                if !is_valid_name(&edge.scene)
                    || !is_valid_name(&edge.action_id)
                    || !is_valid_name(&edge.next_node)
                {
                    return Err(RoutineError::InvalidData(format!(
                        "Invalid naming in edge {}: scene='{}', action='{}', next='{}'",
                        edge.id, edge.scene, edge.action_id, edge.next_node
                    )));
                }
                if trigger_scenes.contains(&edge.scene) {
                    return Err(RoutineError::InvalidData(format!(
                        "Duplicate trigger scene '{}' in node {}",
                        edge.scene, node.id
                    )));
                }
                trigger_scenes.push(edge.scene.clone());

                if Some(&edge.scene) == node.complete_scene.as_ref() {
                    return Err(RoutineError::InvalidData(format!(
                        "Edge {} trigger scene '{}' conflicts with complete_scene of node {}",
                        edge.id, edge.scene, node.id
                    )));
                }
                if self.pause_scenes.contains(&edge.scene) {
                    return Err(RoutineError::InvalidData(format!(
                        "Edge {} trigger scene '{}' cannot be in pause_scenes",
                        edge.id, edge.scene
                    )));
                }
                if !is_valid_budget(edge.timeout_ms) || edge.timeout_ms > self.timeout_ms {
                    return Err(RoutineError::InvalidData(format!(
                        "Edge {} timeout_ms ({} ms) exceeds graph timeout ({} ms)",
                        edge.id, edge.timeout_ms, self.timeout_ms
                    )));
                }
                if edge.expected_scenes.is_empty() || edge.expected_scenes.len() > 16 {
                    return Err(RoutineError::InvalidData(format!(
                        "Edge {} expected_scenes length must be 1..=16",
                        edge.id
                    )));
                }
                let mut distinct_expected = Vec::new();
                for exp in &edge.expected_scenes {
                    if !is_valid_name(exp) || self.pause_scenes.contains(exp) {
                        return Err(RoutineError::InvalidData(format!(
                            "Edge {} invalid expected scene: {}",
                            edge.id, exp
                        )));
                    }
                    if distinct_expected.contains(exp) {
                        return Err(RoutineError::InvalidData(format!(
                            "Edge {} has duplicate expected scene: {}",
                            edge.id, exp
                        )));
                    }
                    distinct_expected.push(exp.clone());
                }
            }
        }

        if !node_map.contains_key(&self.start_node) {
            return Err(RoutineError::MissingNode(format!(
                "start_node '{}' not found in graph nodes",
                self.start_node
            )));
        }

        if !self.nodes.iter().any(|n| n.complete_scene.is_some()) {
            return Err(RoutineError::InvalidData(
                "Routine graph has no complete_scene terminal node".into(),
            ));
        }

        for node in &self.nodes {
            for edge in &node.edges {
                if !node_map.contains_key(&edge.next_node) {
                    return Err(RoutineError::MissingNode(format!(
                        "Edge {} in node {} targets nonexistent next_node '{}'",
                        edge.id, node.id, edge.next_node
                    )));
                }
            }
        }

        // Reachability analysis from start_node
        let mut reachable = Vec::new();
        let mut stack = vec![self.start_node.clone()];
        while let Some(current_id) = stack.pop() {
            if !reachable.contains(&current_id) {
                reachable.push(current_id.clone());
                if let Some(node) = node_map.get(&current_id) {
                    for edge in &node.edges {
                        stack.push(edge.next_node.clone());
                    }
                }
            }
        }

        if reachable.len() != self.nodes.len() {
            let unreachable: Vec<String> = self
                .nodes
                .iter()
                .filter(|n| !reachable.contains(&n.id))
                .map(|n| n.id.clone())
                .collect();
            return Err(RoutineError::UnreachableNode(format!(
                "Routine graph contains unreachable nodes from start_node '{}': {:?}",
                self.start_node, unreachable
            )));
        }

        Ok(())
    }
}

/// Target, geometry, and context binding parameters for a routine execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineBinding {
    pub target_id: String,
    pub geometry_id: String,
    pub context_id: String,
}

impl RoutineBinding {
    pub fn new(
        target_id: impl Into<String>,
        geometry_id: impl Into<String>,
        context_id: impl Into<String>,
    ) -> Self {
        Self {
            target_id: target_id.into(),
            geometry_id: geometry_id.into(),
            context_id: context_id.into(),
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.target_id.trim().is_empty()
            && !self.geometry_id.trim().is_empty()
            && !self.context_id.trim().is_empty()
    }
}

/// A qualified observation frame delivered to the transition runner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineObservation {
    pub time_ms: f64,
    pub scene: String,
    pub binding: RoutineBinding,
    #[serde(default)]
    pub fresh: bool,
    #[serde(default)]
    pub target_ready: bool,
    #[serde(default)]
    pub context_verified: bool,
    #[serde(default)]
    pub input_owned: bool,
    #[serde(default)]
    pub control_verified: bool,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub user_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome_for_proposal_id: Option<String>,
}

/// A dispatch acknowledgement receipt returned after physical input release.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineReceipt {
    pub proposal_id: String,
    pub action_id: String,
    pub time_ms: f64,
    pub accepted: bool,
    pub input_released: bool,
}

impl RoutineReceipt {
    pub fn new(
        proposal_id: impl Into<String>,
        action_id: impl Into<String>,
        time_ms: f64,
        accepted: bool,
        input_released: bool,
    ) -> Self {
        Self {
            proposal_id: proposal_id.into(),
            action_id: action_id.into(),
            time_ms,
            accepted,
            input_released,
        }
    }
}

/// Decision emitted by the routine runner on each observation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineDecision {
    pub node_id: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub stopped: bool,
}

impl RoutineDecision {
    pub fn is_proposal(&self) -> bool {
        self.proposal_id.is_some()
    }
}

/// Pure, bounded transition runner for data-driven routines.
///
/// Evaluates observations against the verified graph, generates unique action proposals,
/// validates release receipts, and advances transitions upon measured outcomes.
#[derive(Debug)]
pub struct RoutineRunner {
    graph: RoutineGraph,
    binding: RoutineBinding,
    nodes: BTreeMap<String, RoutineNode>,
    run_id: String,
    node: String,
    pending: Option<RoutineEdge>,
    proposal: Option<String>,
    first_time_ms: f64,
    last_time_ms: f64,
    proposed_time_ms: f64,
    receipt_time_ms: f64,
    actions_count: usize,
    stop_reason: Option<String>,
    completed: bool,
}

impl RoutineRunner {
    /// Constructs a new `RoutineRunner`.
    ///
    /// Validates graph structure and ensures all referenced action IDs exist in `trusted_actions`.
    pub fn new(
        graph: RoutineGraph,
        binding: RoutineBinding,
        trusted_actions: &[&str],
        replay_run_id: Option<String>,
    ) -> Result<Self, RoutineError> {
        if !binding.is_valid() {
            return Err(RoutineError::InvalidData(
                "Routine must be bound to a visit, geometry, and target".into(),
            ));
        }

        graph.validate()?;

        for node in &graph.nodes {
            for edge in &node.edges {
                if !trusted_actions.contains(&edge.action_id.as_str()) {
                    return Err(RoutineError::UnregisteredAction(format!(
                        "Routine requests unregistered action '{}'",
                        edge.action_id
                    )));
                }
            }
        }

        let run_id = replay_run_id.unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());

        if run_id.trim().is_empty() || run_id.len() > 128 {
            return Err(RoutineError::InvalidData("Invalid run_id length".into()));
        }

        let mut nodes = BTreeMap::new();
        for node in &graph.nodes {
            nodes.insert(node.id.clone(), node.clone());
        }

        let start_node = graph.start_node.clone();

        Ok(Self {
            graph,
            binding,
            nodes,
            run_id,
            node: start_node,
            pending: None,
            proposal: None,
            first_time_ms: -1.0,
            last_time_ms: -1.0,
            proposed_time_ms: 0.0,
            receipt_time_ms: -1.0,
            actions_count: 0,
            stop_reason: None,
            completed: false,
        })
    }

    pub fn current_node(&self) -> &str {
        &self.node
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn is_completed(&self) -> bool {
        self.completed
    }

    pub fn is_stopped(&self) -> bool {
        self.stop_reason.is_some()
    }

    pub fn stop_reason(&self) -> Option<&str> {
        self.stop_reason.as_deref()
    }

    pub fn actions_dispatched(&self) -> usize {
        self.actions_count
    }

    pub fn pending_proposal(&self) -> Option<&str> {
        self.proposal.as_deref()
    }

    /// Evaluates a sensory observation frame and advances routine state.
    pub fn observe(&mut self, frame: &RoutineObservation) -> RoutineDecision {
        if let Some(ref reason) = self.stop_reason {
            return self.wait(reason);
        }

        // Completion is a terminal observed outcome
        if self.completed {
            let matches_complete = frame.binding == self.binding
                && frame.fresh
                && frame.context_verified
                && frame.target_ready
                && (self.graph.observation_only || frame.input_owned)
                && !frame.cancelled
                && !frame.user_active
                && Some(&frame.scene) == self.nodes[&self.node].complete_scene.as_ref();

            return if matches_complete {
                self.done()
            } else {
                self.wait("closed-routine-left-completion")
            };
        }

        // Cancellation and user takeover triggers
        if frame.cancelled || frame.user_active {
            return self.stop(if frame.cancelled {
                "routine-cancelled"
            } else {
                "user-takeover"
            });
        }

        // Context and ownership validation
        if frame.binding != self.binding {
            return self.stop("bound-context-changed");
        }
        if !self.graph.observation_only && (!frame.target_ready || !frame.input_owned) {
            return self.stop("target-or-input-ownership-lost");
        }

        // Monotonic time verification
        if !frame.time_ms.is_finite()
            || frame.time_ms < 0.0
            || (self.last_time_ms >= 0.0 && frame.time_ms <= self.last_time_ms)
        {
            return self.wait("invalid-or-repeated-time");
        }
        self.last_time_ms = frame.time_ms;
        if self.first_time_ms < 0.0 {
            self.first_time_ms = frame.time_ms;
        }

        // Routine-level timeout check (observation-only waits have no deadline)
        if !self.completed
            && !self.graph.observation_only
            && (frame.time_ms - self.first_time_ms >= self.graph.timeout_ms)
        {
            return self.stop("routine-deadline-exceeded");
        }

        // Transition-level timeout check
        if let Some(ref pending) = self.pending {
            if frame.time_ms - self.proposed_time_ms >= pending.timeout_ms {
                return self.stop("transition-deadline-exceeded");
            }
        }

        // Observation readiness checks
        if !frame.fresh || !frame.context_verified || !frame.target_ready {
            return self.wait("observation-not-ready");
        }
        if self.graph.pause_scenes.contains(&frame.scene) {
            return self.wait("scene-pause");
        }

        // Handle active pending transition
        if let Some(ref pending) = self.pending {
            if self.receipt_time_ms < 0.0 {
                return self.wait("dispatch-receipt-required");
            }
            if frame.time_ms <= self.receipt_time_ms
                || !pending.expected_scenes.contains(&frame.scene)
            {
                return self.wait("observed-outcome-required");
            }

            // Outcome binding contract check
            if pending.requires_outcome_binding
                && frame.outcome_for_proposal_id.as_deref() != self.proposal.as_deref()
            {
                return self.wait("outcome-proposal-binding-required");
            }

            // Transition confirmed!
            self.node = pending.next_node.clone();
            self.pending = None;
            self.proposal = None;
            self.receipt_time_ms = -1.0;
        }

        // Check node completion
        let node = &self.nodes[&self.node];
        if node.complete_scene.as_deref() == Some(&frame.scene) {
            self.completed = true;
            return self.done();
        }

        // Evaluate next transition edge
        let edge = match node.edges.iter().find(|e| e.scene == frame.scene) {
            Some(e) => e.clone(),
            None => return self.wait("scene-not-applicable"),
        };

        if edge.requires_control && !frame.control_verified {
            return self.wait("action-control-unverified");
        }

        if self.actions_count >= self.graph.max_actions {
            return self.stop("action-budget-exceeded");
        }

        // Propose action
        self.actions_count += 1;
        let proposal_id = format!("{}/{}/{}", self.run_id, self.graph.id, self.actions_count);
        self.proposed_time_ms = frame.time_ms;
        self.pending = Some(edge.clone());
        self.proposal = Some(proposal_id.clone());

        RoutineDecision {
            node_id: self.node.clone(),
            reason: "action-proposed".into(),
            proposal_id: Some(proposal_id),
            action_id: Some(edge.action_id),
            completed: false,
            stopped: false,
        }
    }

    /// Records physical input release receipt from the input dispatcher.
    pub fn record_receipt(&mut self, receipt: &RoutineReceipt) {
        if self.stop_reason.is_some() || self.completed {
            return;
        }

        let is_valid = match self.pending {
            Some(ref pending) => {
                self.receipt_time_ms < 0.0
                    && self.proposal.as_deref() == Some(&receipt.proposal_id)
                    && pending.action_id == receipt.action_id
                    && receipt.accepted
                    && receipt.input_released
                    && receipt.time_ms.is_finite()
                    && receipt.time_ms >= self.last_time_ms
                    && (receipt.time_ms - self.first_time_ms < self.graph.timeout_ms)
                    && (receipt.time_ms - self.proposed_time_ms < pending.timeout_ms)
            }
            None => false,
        };

        if !is_valid {
            self.stop("dispatch-unconfirmed");
        } else {
            self.receipt_time_ms = receipt.time_ms;
            self.last_time_ms = receipt.time_ms;
        }
    }

    fn wait(&self, reason: &str) -> RoutineDecision {
        RoutineDecision {
            node_id: self.node.clone(),
            reason: reason.into(),
            proposal_id: None,
            action_id: None,
            completed: false,
            stopped: self.stop_reason.is_some(),
        }
    }

    fn stop(&mut self, reason: &str) -> RoutineDecision {
        self.stop_reason = Some(reason.into());
        self.pending = None;
        self.proposal = None;
        self.wait(reason)
    }

    fn done(&self) -> RoutineDecision {
        RoutineDecision {
            node_id: self.node.clone(),
            reason: "observed-completion".into(),
            proposal_id: None,
            action_id: None,
            completed: true,
            stopped: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_valid_graph() -> RoutineGraph {
        RoutineGraph {
            schema_version: 1,
            id: "sample-routine".into(),
            game_id: "w101".into(),
            start_node: "start".into(),
            timeout_ms: 30_000.0,
            max_actions: 10,
            pause_scenes: vec!["loading".into()],
            observation_only: false,
            nodes: vec![
                RoutineNode {
                    id: "start".into(),
                    edges: vec![RoutineEdge {
                        id: "edge-1".into(),
                        scene: "ready".into(),
                        action_id: "press-x".into(),
                        expected_scenes: vec!["dialogue".into()],
                        next_node: "in-dialogue".into(),
                        timeout_ms: 5000.0,
                        requires_control: false,
                        requires_outcome_binding: false,
                    }],
                    complete_scene: None,
                },
                RoutineNode {
                    id: "in-dialogue".into(),
                    edges: vec![RoutineEdge {
                        id: "edge-2".into(),
                        scene: "dialogue".into(),
                        action_id: "click-next".into(),
                        expected_scenes: vec!["finished".into()],
                        next_node: "done-node".into(),
                        timeout_ms: 5000.0,
                        requires_control: false,
                        requires_outcome_binding: true,
                    }],
                    complete_scene: None,
                },
                RoutineNode {
                    id: "done-node".into(),
                    edges: vec![],
                    complete_scene: Some("finished".into()),
                },
            ],
        }
    }

    #[test]
    fn test_valid_graph_validation() {
        let graph = sample_valid_graph();
        assert!(graph.validate().is_ok());

        // Test serialization roundtrip
        let json = graph.to_json().expect("Serialization failed");
        let parsed = RoutineGraph::from_json(&json).expect("Deserialization failed");
        assert_eq!(graph, parsed);
    }

    #[test]
    fn test_unreachable_node_rejected() {
        let mut graph = sample_valid_graph();
        graph.nodes.push(RoutineNode {
            id: "orphaned-node".into(),
            edges: vec![],
            complete_scene: Some("orphaned-scene".into()),
        });

        match graph.validate() {
            Err(RoutineError::UnreachableNode(msg)) => {
                assert!(msg.contains("orphaned-node"));
            }
            res => panic!("Expected UnreachableNode error, got {:?}", res),
        }
    }

    #[test]
    fn test_unregistered_action_rejected() {
        let graph = sample_valid_graph();
        let binding = RoutineBinding::new("target1", "geom1", "ctx1");
        let trusted = vec!["press-x"]; // Missing "click-next"

        let res = RoutineRunner::new(graph, binding, &trusted, None);
        match res {
            Err(RoutineError::UnregisteredAction(msg)) => {
                assert!(msg.contains("click-next"));
            }
            _ => panic!("Expected UnregisteredAction error, got {:?}", res),
        }
    }

    #[test]
    fn test_full_routine_lifecycle_execution() {
        let graph = sample_valid_graph();
        let binding = RoutineBinding::new("target1", "geom1", "ctx1");
        let trusted = vec!["press-x", "click-next"];

        let mut runner =
            RoutineRunner::new(graph, binding.clone(), &trusted, Some("test-run-1".into()))
                .expect("Runner setup failed");

        assert_eq!(runner.current_node(), "start");
        assert!(!runner.is_completed());

        // 1. Observe "ready" -> action proposed
        let obs1 = RoutineObservation {
            time_ms: 100.0,
            scene: "ready".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        let dec1 = runner.observe(&obs1);
        assert!(dec1.is_proposal());
        assert_eq!(dec1.action_id.as_deref(), Some("press-x"));
        let proposal1 = dec1.proposal_id.unwrap();
        assert_eq!(proposal1, "test-run-1/sample-routine/1");

        // 2. Before receipt: observe requires receipt
        let obs_waiting = RoutineObservation {
            time_ms: 150.0,
            scene: "dialogue".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        let dec_waiting = runner.observe(&obs_waiting);
        assert_eq!(dec_waiting.reason, "dispatch-receipt-required");

        // 3. Record release receipt
        runner.record_receipt(&RoutineReceipt::new(
            proposal1.clone(),
            "press-x",
            160.0,
            true,
            true,
        ));

        // 4. Observe expected outcome "dialogue" at t=200ms -> advances to "in-dialogue" and proposes "click-next"
        let obs2 = RoutineObservation {
            time_ms: 200.0,
            scene: "dialogue".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        let dec2 = runner.observe(&obs2);
        assert_eq!(runner.current_node(), "in-dialogue");
        assert!(dec2.is_proposal());
        assert_eq!(dec2.action_id.as_deref(), Some("click-next"));
        let proposal2 = dec2.proposal_id.unwrap();

        // 5. Record receipt for second action
        runner.record_receipt(&RoutineReceipt::new(
            proposal2.clone(),
            "click-next",
            250.0,
            true,
            true,
        ));

        // 6. Edge 2 requires outcome binding: observing "finished" without outcome_for_proposal_id waits
        let obs3_unbound = RoutineObservation {
            time_ms: 300.0,
            scene: "finished".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        let dec3_unbound = runner.observe(&obs3_unbound);
        assert_eq!(dec3_unbound.reason, "outcome-proposal-binding-required");

        // 7. Observe with proper outcome binding -> advances to "done-node" and marks completed!
        let obs3_bound = RoutineObservation {
            time_ms: 350.0,
            scene: "finished".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: Some(proposal2),
        };
        let dec3_bound = runner.observe(&obs3_bound);
        assert_eq!(runner.current_node(), "done-node");
        assert!(dec3_bound.completed);
        assert!(runner.is_completed());
        assert_eq!(dec3_bound.reason, "observed-completion");
    }

    #[test]
    fn test_user_takeover_and_cancellation() {
        let graph = sample_valid_graph();
        let binding = RoutineBinding::new("target1", "geom1", "ctx1");
        let trusted = vec!["press-x", "click-next"];

        let mut runner = RoutineRunner::new(graph, binding.clone(), &trusted, None).unwrap();

        // User active flag halts execution
        let obs = RoutineObservation {
            time_ms: 100.0,
            scene: "ready".into(),
            binding,
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: true,
            outcome_for_proposal_id: None,
        };
        let dec = runner.observe(&obs);
        assert!(dec.stopped);
        assert_eq!(dec.reason, "user-takeover");
        assert!(runner.is_stopped());
    }

    #[test]
    fn test_routine_and_transition_deadlines() {
        let graph = sample_valid_graph();
        let binding = RoutineBinding::new("target1", "geom1", "ctx1");
        let trusted = vec!["press-x", "click-next"];

        let mut runner = RoutineRunner::new(graph, binding.clone(), &trusted, None).unwrap();

        // Action proposed at t=100.0ms (edge timeout is 5000.0ms)
        let obs1 = RoutineObservation {
            time_ms: 100.0,
            scene: "ready".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        runner.observe(&obs1);

        // Advance time past transition deadline (100 + 5100 = 5200ms)
        let obs_expired = RoutineObservation {
            time_ms: 5200.0,
            scene: "ready".into(),
            binding,
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: true,
            control_verified: true,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        let dec = runner.observe(&obs_expired);
        assert!(dec.stopped);
        assert_eq!(dec.reason, "transition-deadline-exceeded");
    }

    #[test]
    fn test_shared_observation_only_wait_card_parity() {
        const WAIT_CARD_JSON: &str = include_str!(
            "../../../ProjectMaelstrom/ProjectMaelstrom/Resources/Routines/w101-wait-for-quest-party.json"
        );
        let graph = RoutineGraph::from_json(WAIT_CARD_JSON)
            .expect("shared Team Up wait card must validate identically in Rust");
        assert!(graph.observation_only);
        assert_eq!(graph.timeout_ms, 0.0);
        assert_eq!(graph.max_actions, 0);

        let binding = RoutineBinding::new("pid-1", "1280x720", "teamup");
        let mut runner = RoutineRunner::new(graph, binding.clone(), &[], None).unwrap();

        // Wait through Loading and Unknown over a 2-hour span with zero input ownership.
        let loading = RoutineObservation {
            time_ms: 1_000.0,
            scene: "Loading".into(),
            binding: binding.clone(),
            fresh: true,
            target_ready: true,
            context_verified: true,
            input_owned: false,
            control_verified: false,
            cancelled: false,
            user_active: false,
            outcome_for_proposal_id: None,
        };
        let dec1 = runner.observe(&loading);
        assert!(!dec1.stopped && !dec1.completed && !dec1.is_proposal());
        assert_eq!(dec1.reason, "scene-pause");

        let waiting = RoutineObservation {
            time_ms: 7_201_000.0, // +2 hours
            scene: "WaitingForParty".into(),
            ..loading.clone()
        };
        let dec2 = runner.observe(&waiting);
        assert!(!dec2.stopped && !dec2.completed && !dec2.is_proposal());

        let landed = RoutineObservation {
            time_ms: 7_205_000.0,
            scene: "VerifiedPartyLanding".into(),
            ..loading
        };
        let dec3 = runner.observe(&landed);
        assert!(dec3.completed && !dec3.stopped && !dec3.is_proposal());
        assert_eq!(runner.actions_dispatched(), 0);
    }
}
