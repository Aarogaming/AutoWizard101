#![forbid(unsafe_code)]
//! `causal_dag`: Typed Causal DAG-RAG procedural memory (`PROP-DAG-RAG-01`)
//! unifying `SubDeck`s, `zone.nav` connectors, crafting trees, and UI menus into
//! `Precondition -> Card -> Postcondition` edges solved deterministically backward.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.memory.causal-solve",
        inputs: &["causal-edges", "goal"],
        outputs: &["precondition-chain"],
        subscribes: &[crate::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet, BinaryHeap};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Reverse;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalEdge {
    pub card_id: String,
    pub from_state: String,
    pub to_state: String,
    pub cost: u32,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DagSolveResult {
    Solved(Vec<String>),
    MissingBridge {
        frontier_states: Vec<String>,
        goal_state: String,
    },
}

/// Directed Acyclic / Causal procedural memory solved deterministically backward.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalDag {
    edges: Vec<CausalEdge>,
}

impl CausalDag {
    pub fn add_edge(&mut self, edge: CausalEdge) {
        self.edges.push(edge);
    }

    /// Permanently welds a newly discovered & post-condition-verified bridge edge
    /// (e.g. from Tier-4 VLM or Shadow Mode) so future runs solve deterministically.
    pub fn weld_verified_bridge(
        &mut self,
        card_id: impl Into<String>,
        from_state: impl Into<String>,
        to_state: impl Into<String>,
        cost: u32,
        postcondition_verified: bool,
    ) -> bool {
        if !postcondition_verified {
            return false;
        }
        self.edges.push(CausalEdge {
            card_id: card_id.into(),
            from_state: from_state.into(),
            to_state: to_state.into(),
            cost,
            verified: true,
        });
        true
    }

    /// Solves backward from `goal_state` to `current_state` over verified edges using
    /// minimum-cost Dijkstra over `CausalEdge::cost`.
    pub fn solve_backward(&self, current_state: &str, goal_state: &str) -> DagSolveResult {
        if current_state == goal_state {
            return DagSolveResult::Solved(Vec::new());
        }

        let mut rev_adj: BTreeMap<&str, Vec<&CausalEdge>> = BTreeMap::new();
        for e in &self.edges {
            if e.verified {
                rev_adj.entry(e.to_state.as_str()).or_default().push(e);
            }
        }

        let mut heap: BinaryHeap<Reverse<(u64, &str)>> = BinaryHeap::new();
        let mut dist: BTreeMap<&str, u64> = BTreeMap::new();
        let mut next_hop: BTreeMap<&str, &CausalEdge> = BTreeMap::new();
        dist.insert(goal_state, 0);
        heap.push(Reverse((0, goal_state)));

        while let Some(Reverse((cost, state))) = heap.pop() {
            if dist.get(state).copied().unwrap_or(u64::MAX) < cost {
                continue;
            }
            if state == current_state {
                let mut plan = Vec::new();
                let mut cursor = current_state;
                let mut seen = BTreeSet::new();
                while cursor != goal_state {
                    if !seen.insert(cursor) {
                        break;
                    }
                    let Some(&edge) = next_hop.get(cursor) else {
                        break;
                    };
                    plan.push(edge.card_id.clone());
                    cursor = edge.to_state.as_str();
                }
                if cursor == goal_state {
                    return DagSolveResult::Solved(plan);
                }
                break;
            }
            if let Some(incoming) = rev_adj.get(state) {
                for &edge in incoming {
                    let prev = edge.from_state.as_str();
                    let next_cost = cost.saturating_add(u64::from(edge.cost));
                    let best = dist.get(prev).copied().unwrap_or(u64::MAX);
                    if next_cost < best {
                        dist.insert(prev, next_cost);
                        next_hop.insert(prev, edge);
                        heap.push(Reverse((next_cost, prev)));
                    }
                }
            }
        }

        DagSolveResult::MissingBridge {
            frontier_states: dist.into_keys().map(|s| s.to_string()).collect(),
            goal_state: goal_state.to_string(),
        }
    }
}

/// Contract of `core.memory.causal-solve`: chain verified edges from one state to a goal.
pub struct SolveCausal;

/// The states a causal chain must join.
pub struct SolveRequest<'a> {
    pub current_state: &'a str,
    pub goal_state: &'a str,
}

impl crate::data_service::Capability for SolveCausal {
    const ID: &'static str = "core.memory.causal-solve";
    type Request<'a> = SolveRequest<'a>;
    type Response = DagSolveResult;
}

impl crate::data_service::CapabilityProvider<SolveCausal> for CausalDag {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, request: SolveRequest<'_>) -> DagSolveResult {
        self.solve_backward(request.current_state, request.goal_state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causal_dag_solves_backward_and_welds_only_verified_bridges() {
        let mut dag = CausalDag::default();
        dag.add_edge(CausalEdge {
            card_id: "open_bench".into(),
            from_state: "near_bench".into(),
            to_state: "bench_open".into(),
            cost: 1,
            verified: true,
        });
        dag.add_edge(CausalEdge {
            card_id: "craft_planks".into(),
            from_state: "bench_open".into(),
            to_state: "has_planks".into(),
            cost: 1,
            verified: true,
        });

        // Missing edge from "in_forest" -> "near_bench"
        assert!(matches!(
            dag.solve_backward("in_forest", "has_planks"),
            DagSolveResult::MissingBridge { .. }
        ));

        // Unverified bridge must NOT weld
        assert!(!dag.weld_verified_bridge("walk_bench", "in_forest", "near_bench", 2, false));
        // Verified bridge welds permanently
        assert!(dag.weld_verified_bridge("walk_bench", "in_forest", "near_bench", 2, true));

        assert_eq!(
            dag.solve_backward("in_forest", "has_planks"),
            DagSolveResult::Solved(alloc::vec![
                "walk_bench".into(),
                "open_bench".into(),
                "craft_planks".into(),
            ])
        );
    }

    #[test]
    fn causal_dag_prefers_lower_total_cost_over_fewer_hops() {
        let mut dag = CausalDag::default();
        dag.add_edge(CausalEdge {
            card_id: "expensive_direct".into(),
            from_state: "start".into(),
            to_state: "goal".into(),
            cost: 100,
            verified: true,
        });
        dag.add_edge(CausalEdge {
            card_id: "cheap_step_1".into(),
            from_state: "start".into(),
            to_state: "mid".into(),
            cost: 1,
            verified: true,
        });
        dag.add_edge(CausalEdge {
            card_id: "cheap_step_2".into(),
            from_state: "mid".into(),
            to_state: "goal".into(),
            cost: 2,
            verified: true,
        });

        assert_eq!(
            dag.solve_backward("start", "goal"),
            DagSolveResult::Solved(alloc::vec!["cheap_step_1".into(), "cheap_step_2".into()])
        );
    }
}
