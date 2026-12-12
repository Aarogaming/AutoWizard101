#![forbid(unsafe_code)]
//! `ui_transaction`: Game-neutral modal UI transaction state machine (`PROP-UI-TX-01`),
//! normalized screen-state widget vocabulary (`PROP-UI-STATE-01`), and declarative menu-graph
//! traversal (`PROP-MENU-GRAPH-01`) unifying 2D menu/dialog/inventory traversal across desktop
//! apps, W101, Skyrim, Tropico, and Minecraft inventories.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.ui.modal-transaction",
        inputs: &["menu-graph", "observations"],
        outputs: &["step-proposal", "phase"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiTxPhase {
    Idle,
    OpenPending,
    ConfirmScreen,
    ActuateTarget,
    VerifyDelta,
    CloseModal,
    Committed,
    Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTxObservation {
    pub screen_confirmed: bool,
    pub state_hash_surprise: bool,
    pub target_delta_observed: bool,
    pub modal_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTransactionMachine {
    pub phase: UiTxPhase,
    pub max_retries: u32,
    pub retries: u32,
}

impl UiTransactionMachine {
    pub fn new(max_retries: u32) -> Self {
        Self {
            phase: UiTxPhase::Idle,
            max_retries,
            retries: 0,
        }
    }

    pub fn begin(&mut self) {
        self.phase = UiTxPhase::OpenPending;
        self.retries = 0;
    }

    /// Advances the modal UI transaction deterministically based on current sensor observations.
    pub fn step(&mut self, obs: UiTxObservation) -> UiTxPhase {
        if obs.state_hash_surprise && !matches!(self.phase, UiTxPhase::Idle | UiTxPhase::Committed)
        {
            self.phase = UiTxPhase::Aborted;
            return self.phase;
        }
        match self.phase {
            UiTxPhase::Idle | UiTxPhase::Committed | UiTxPhase::Aborted => {}
            UiTxPhase::OpenPending => {
                self.phase = if obs.screen_confirmed {
                    UiTxPhase::ActuateTarget
                } else {
                    UiTxPhase::ConfirmScreen
                };
            }
            UiTxPhase::ConfirmScreen => {
                if obs.screen_confirmed {
                    self.phase = UiTxPhase::ActuateTarget;
                } else {
                    self.retries += 1;
                    if self.retries > self.max_retries {
                        self.phase = UiTxPhase::Aborted;
                    }
                }
            }
            UiTxPhase::ActuateTarget => {
                self.phase = UiTxPhase::VerifyDelta;
            }
            UiTxPhase::VerifyDelta => {
                if obs.target_delta_observed {
                    self.phase = if obs.modal_closed {
                        UiTxPhase::Committed
                    } else {
                        UiTxPhase::CloseModal
                    };
                } else {
                    self.retries += 1;
                    if self.retries > self.max_retries {
                        self.phase = UiTxPhase::Aborted;
                    } else {
                        self.phase = UiTxPhase::ActuateTarget;
                    }
                }
            }
            UiTxPhase::CloseModal => {
                if obs.modal_closed {
                    self.phase = UiTxPhase::Committed;
                } else {
                    self.retries += 1;
                    if self.retries > self.max_retries {
                        self.phase = UiTxPhase::Aborted;
                    }
                }
            }
        }
        self.phase
    }
}

/// Game-neutral UI widget taxonomy (`PROP-UI-STATE-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiWidgetKind {
    Label,
    Button,
    Slot,
    Bar,
    List,
    Prompt,
    Unknown,
}

/// Normalized widget descriptor published from ROI/OCR/UIA observations (`PROP-UI-STATE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiWidgetDescriptor {
    pub widget_id: String,
    pub kind: UiWidgetKind,
    pub normalized_text: Option<String>,
    pub interactive: bool,
}

/// Game-neutral screen-state snapshot representing any 2D HUD or modal screen (`PROP-UI-STATE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedScreenState {
    pub screen_id: String,
    /// Ordered stack of open modals (`["spellbook", "deck_tab"]` or `["inventory"]`).
    pub modal_stack: Vec<String>,
    pub focus_owner: Option<String>,
    pub widgets: Vec<UiWidgetDescriptor>,
    /// Explicit `true` when screen layout is unrecognized — never guessed as a known modal.
    pub is_unknown: bool,
}

/// Single node in a declarative menu topology (`PROP-MENU-GRAPH-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuNodeSpec {
    pub node_id: String,
    pub expected_modal_flag: u32,
    #[serde(default)]
    pub exit_intent: Option<String>,
}

/// Directed transition edge between two menu nodes (`PROP-MENU-GRAPH-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuEdgeSpec {
    pub from_node: String,
    pub to_node: String,
    pub trigger_intent: String,
    pub cost_units: u32,
    pub max_retries: u32,
}

/// Declarative menu topology consumed by [`UiTransactionMachine`] (`PROP-MENU-GRAPH-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuGraphSpec {
    pub nodes: Vec<MenuNodeSpec>,
    pub edges: Vec<MenuEdgeSpec>,
}

/// Computes the minimum-cost sequence of [`MenuEdgeSpec`] hops from `start_node` to `goal_node`
/// via deterministic Dijkstra search.
pub fn plan_menu_path(
    graph: &MenuGraphSpec,
    start_node: &str,
    goal_node: &str,
) -> Result<Vec<MenuEdgeSpec>, String> {
    if !graph.nodes.iter().any(|n| n.node_id == start_node) {
        return Err(format!("unknown start menu node '{start_node}'"));
    }
    if !graph.nodes.iter().any(|n| n.node_id == goal_node) {
        return Err(format!("unknown goal menu node '{goal_node}'"));
    }
    if start_node == goal_node {
        return Ok(Vec::new());
    }

    let mut dist: BTreeMap<String, u64> = BTreeMap::new();
    let mut prev: BTreeMap<String, (String, MenuEdgeSpec)> = BTreeMap::new();
    let mut unvisited: Vec<String> = graph.nodes.iter().map(|n| n.node_id.clone()).collect();
    unvisited.sort();
    unvisited.dedup();
    dist.insert(start_node.to_string(), 0);

    while !unvisited.is_empty() {
        let Some((best_idx, curr)) = unvisited
            .iter()
            .enumerate()
            .filter_map(|(i, n)| dist.get(n).map(|&d| (i, n.clone(), d)))
            .min_by(|a, b| a.2.cmp(&b.2).then_with(|| a.1.cmp(&b.1)))
            .map(|(i, n, _)| (i, n))
        else {
            break;
        };
        unvisited.remove(best_idx);
        if curr == goal_node {
            break;
        }
        let curr_d = dist[&curr];
        for edge in graph.edges.iter().filter(|e| e.from_node == curr) {
            let next_d = curr_d.saturating_add(u64::from(edge.cost_units.max(1)));
            let is_better = dist
                .get(&edge.to_node)
                .map_or(true, |&existing| next_d < existing);
            if is_better {
                dist.insert(edge.to_node.clone(), next_d);
                prev.insert(edge.to_node.clone(), (curr.clone(), edge.clone()));
            }
        }
    }

    if !prev.contains_key(goal_node) {
        return Err(format!(
            "no menu transition path from '{start_node}' to '{goal_node}'"
        ));
    }

    let mut path = Vec::new();
    let mut cursor = goal_node.to_string();
    while cursor != start_node {
        let (parent, edge) = prev
            .remove(&cursor)
            .ok_or_else(|| "broken menu path predecessor chain".to_string())?;
        path.push(edge);
        cursor = parent;
    }
    path.reverse();
    Ok(path)
}

/// Executes a planned menu traversal edge-by-edge through [`UiTransactionMachine`], requiring
/// post-condition confirmation (`screen_confirmed && target_delta_observed && modal_closed`) at
/// each hop and aborting fail-closed on surprise or retry exhaustion.
pub fn execute_menu_path_with_observations(
    graph: &MenuGraphSpec,
    start_node: &str,
    goal_node: &str,
    hop_observations: &[Vec<UiTxObservation>],
) -> Result<Vec<(String, UiTxPhase)>, String> {
    let edges = plan_menu_path(graph, start_node, goal_node)?;
    if hop_observations.len() < edges.len() {
        return Err(format!(
            "insufficient hop observations: got {}, need {} hops",
            hop_observations.len(),
            edges.len()
        ));
    }

    let mut receipts = Vec::with_capacity(edges.len());
    for (hop_idx, edge) in edges.iter().enumerate() {
        let mut machine = UiTransactionMachine::new(edge.max_retries);
        machine.begin();
        for &obs in &hop_observations[hop_idx] {
            let phase = machine.step(obs);
            if matches!(phase, UiTxPhase::Committed | UiTxPhase::Aborted) {
                break;
            }
        }
        if machine.phase != UiTxPhase::Committed {
            return Err(format!(
                "menu hop {} ('{}' -> '{}' via '{}') ended in {:?} instead of Committed",
                hop_idx, edge.from_node, edge.to_node, edge.trigger_intent, machine.phase
            ));
        }
        receipts.push((edge.to_node.clone(), machine.phase));
    }
    Ok(receipts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_tx_commits_on_verified_delta_and_aborts_on_surprise_or_retry_exhaustion() {
        let mut tx = UiTransactionMachine::new(2);
        tx.begin();
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: false,
                modal_closed: false,
            }),
            UiTxPhase::ActuateTarget
        );
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: false,
                modal_closed: false,
            }),
            UiTxPhase::VerifyDelta
        );
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: true,
                modal_closed: false,
            }),
            UiTxPhase::CloseModal
        );
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: true,
                modal_closed: true,
            }),
            UiTxPhase::Committed
        );

        let mut aborted = UiTransactionMachine::new(1);
        aborted.begin();
        assert_eq!(
            aborted.step(UiTxObservation {
                screen_confirmed: false,
                state_hash_surprise: true,
                target_delta_observed: false,
                modal_closed: false,
            }),
            UiTxPhase::Aborted
        );
    }

    #[test]
    fn traverses_w101_and_minecraft_menu_graphs_with_same_executor_and_normalized_state() {
        let w101_screen = NormalizedScreenState {
            screen_id: "w101.spellbook.decks".into(),
            modal_stack: alloc::vec!["spellbook".into(), "decks".into()],
            focus_owner: Some("deck_slot_1".into()),
            widgets: alloc::vec![UiWidgetDescriptor {
                widget_id: "equip_btn".into(),
                kind: UiWidgetKind::Button,
                normalized_text: Some("Equip".into()),
                interactive: true,
            }],
            is_unknown: false,
        };
        let mc_screen = NormalizedScreenState {
            screen_id: "mc.inventory.crafting".into(),
            modal_stack: alloc::vec!["inventory".into()],
            focus_owner: Some("slot_0".into()),
            widgets: alloc::vec![UiWidgetDescriptor {
                widget_id: "hotbar_0".into(),
                kind: UiWidgetKind::Slot,
                normalized_text: None,
                interactive: true,
            }],
            is_unknown: false,
        };
        assert!(!w101_screen.is_unknown && !mc_screen.is_unknown);

        let w101_graph = MenuGraphSpec {
            nodes: alloc::vec![
                MenuNodeSpec {
                    node_id: "hud".into(),
                    expected_modal_flag: 0,
                    exit_intent: None
                },
                MenuNodeSpec {
                    node_id: "spellbook".into(),
                    expected_modal_flag: 1,
                    exit_intent: Some("CloseModal".into())
                },
                MenuNodeSpec {
                    node_id: "deck_tab".into(),
                    expected_modal_flag: 3,
                    exit_intent: Some("CloseModal".into())
                },
            ],
            edges: alloc::vec![
                MenuEdgeSpec {
                    from_node: "hud".into(),
                    to_node: "spellbook".into(),
                    trigger_intent: "OpenSpellbook".into(),
                    cost_units: 1,
                    max_retries: 2
                },
                MenuEdgeSpec {
                    from_node: "spellbook".into(),
                    to_node: "deck_tab".into(),
                    trigger_intent: "SelectDeckTab".into(),
                    cost_units: 1,
                    max_retries: 2
                },
            ],
        };

        let mc_graph = MenuGraphSpec {
            nodes: alloc::vec![
                MenuNodeSpec {
                    node_id: "play".into(),
                    expected_modal_flag: 0,
                    exit_intent: None
                },
                MenuNodeSpec {
                    node_id: "inventory".into(),
                    expected_modal_flag: 1,
                    exit_intent: Some("Pause".into())
                },
            ],
            edges: alloc::vec![MenuEdgeSpec {
                from_node: "play".into(),
                to_node: "inventory".into(),
                trigger_intent: "OpenInventory".into(),
                cost_units: 1,
                max_retries: 1
            },],
        };

        let commit_hop = alloc::vec![
            UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: false,
                modal_closed: false
            },
            UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: false,
                modal_closed: false
            },
            UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: true,
                modal_closed: true
            },
        ];

        let w101_res = execute_menu_path_with_observations(
            &w101_graph,
            "hud",
            "deck_tab",
            &[commit_hop.clone(), commit_hop.clone()],
        )
        .unwrap();
        assert_eq!(w101_res.len(), 2);
        assert_eq!(w101_res[1], ("deck_tab".to_string(), UiTxPhase::Committed));

        let mc_res =
            execute_menu_path_with_observations(&mc_graph, "play", "inventory", &[commit_hop])
                .unwrap();
        assert_eq!(
            mc_res,
            alloc::vec![("inventory".to_string(), UiTxPhase::Committed)]
        );
    }
}
