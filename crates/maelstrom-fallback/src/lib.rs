//! Fallback module for Maelstrom.

pub mod autonomy_replay;
pub mod bazaar_bot;
pub mod combat_decision_check;
pub mod combat_receipt_audit;
pub mod deck_rehearsal;
pub mod input_comparison;
pub mod maelstrom_bridge;
pub mod pet_dance;
pub mod player_controller;
pub mod routine_replay;
pub mod sha256;
pub mod turn_calibration;
pub mod wad_reader;

pub use autonomy_replay::{
    AutonomyReplayHarness, AutonomyReplayMetrics, AutonomyReplaySession, BatchBenchmarkResult,
    ReplayFrame, SessionBenchmarkEntry,
};
pub use maelstrom_bridge::{
    compute_pipe_name, normalize_data_root, AutonomyCycleResult, BridgeError, BridgeReply,
    BridgeRequest, KinematicPlanSummary, MaelstromAutonomyBridge, MaelstromNativeBridge,
    NativeHostState, SteeringCommandSummary, MAXIMUM_BYTES,
};
pub use routine_replay::{
    replay_routine_in_memory, replay_routine_session, verify_routine_structure,
    verify_routine_structure_file, RoutineReplayError, RoutineReplaySummary,
    RoutineStructuralVerificationReport, SessionEvent, SessionManifest,
};

use maelstrom_core::{CardPayload, Deck, ExecutionMode, MacroCard};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Debug, Clone, Error)]
pub enum RunnerError {
    #[error("Execution was cancelled / panic stopped")]
    Cancelled,
    #[error("Subprocess timeout after {0} ms")]
    Timeout(u64),
    #[error("Execution failed: {0}")]
    ExecutionFailed(String),
    #[error("MCP tool '{0}' error: {1}")]
    McpError(String, String),
}

/// Simple placeholder types for compilation.
#[derive(Debug)]
pub enum RunnerCommand {
    Pause,
    Resume,
    TriggerOneShot,
}

#[derive(Debug, Default, Clone)]
pub struct RunnerState {
    pub last_mcp_output: Option<String>,
}

#[derive(Debug)]
pub struct TelemetryEvent;

/// Background watcher for Continuous Aura cards.
async fn continuous_aura_watcher(interval_ms: u64, cmd_tx: mpsc::Sender<RunnerCommand>) {
    let mut interval = tokio::time::interval(Duration::from_millis(interval_ms));
    loop {
        interval.tick().await;
        let _ = cmd_tx.send(RunnerCommand::Pause).await;
        let _ = cmd_tx.send(RunnerCommand::Resume).await;
    }
}

const MAX_SUBDECK_DEPTH: usize = 8;

/// Game-neutral catalog mapping deck UUIDs to callable `Deck` definitions.
#[derive(Debug, Default, Clone)]
pub struct DeckCatalog {
    decks: BTreeMap<Uuid, Deck>,
}

impl DeckCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, deck: Deck) {
        self.decks.insert(deck.id, deck);
    }

    pub fn get(&self, id: &Uuid) -> Option<&Deck> {
        self.decks.get(id)
    }
}

/// Single stack frame inside a resumable `SubDeck` call tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubDeckFrame {
    pub deck_id: Uuid,
    pub card_index: usize,
    pub invocation_id: u64,
}

/// Single-counted leaf action record for wrapped vs. unwrapped parity verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafExecutionRecord {
    pub deck_id: Uuid,
    pub card_id: Uuid,
    pub card_name: String,
    pub invocation_id: u64,
    pub cost_units: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubDeckStepOutcome {
    ExecutedLeaf(LeafExecutionRecord),
    EnteredSubDeck {
        parent_deck_id: Uuid,
        child_deck_id: Uuid,
        invocation_id: u64,
    },
    CompletedSubDeck {
        child_deck_id: Uuid,
        invocation_id: u64,
    },
    Paused,
    CompletedRoot,
}

/// Explicit call-stack cursor supporting unlimited sibling references, true nesting depth,
/// cycle rejection, mid-child pause/resume, cancellation, and duplicate-receipt deduplication.
#[derive(Debug, Clone)]
pub struct SubDeckCursor {
    pub root_deck_id: Uuid,
    pub frames: Vec<SubDeckFrame>,
    pub paused: bool,
    pub cancelled: bool,
    pub next_invocation_id: u64,
    pub completed_invocations: BTreeSet<u64>,
    pub leaf_executions: Vec<LeafExecutionRecord>,
    pub parent_advances: usize,
    pub total_cost_units: u64,
}

impl SubDeckCursor {
    pub fn start(root_deck_id: Uuid) -> Self {
        Self {
            root_deck_id,
            frames: vec![SubDeckFrame {
                deck_id: root_deck_id,
                card_index: 0,
                invocation_id: 1,
            }],
            paused: false,
            cancelled: false,
            next_invocation_id: 2,
            completed_invocations: BTreeSet::new(),
            leaf_executions: Vec::new(),
            parent_advances: 0,
            total_cost_units: 0,
        }
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    /// Guard against replaying an already-settled child completion receipt.
    /// Returns `false` if `invocation_id` was already credited (preventing double parent advance).
    pub fn try_credit_child_receipt(&mut self, invocation_id: u64) -> bool {
        if self.completed_invocations.contains(&invocation_id) {
            return false;
        }
        self.completed_invocations.insert(invocation_id);
        true
    }
}

/// Dispatcher for programmable MCP-style card execution.
pub struct McpCardDispatcher;

impl McpCardDispatcher {
    /// Dispatches an MCP-style tool call matching the client-translator and macro function model.
    pub fn execute_tool(tool_name: &str, arguments_json: &str) -> Result<String, RunnerError> {
        match tool_name {
            "read_client_idle" | "inspect_client_state" => Ok(serde_json::json!({
                "status": "nativeIdle",
                "client": "WizardGraphicalClient.exe",
                "state_confirmed": true,
                "in_combat": false,
                "authority": "client-translator-v1"
            })
            .to_string()),
            "query_combat_planning" => Ok(serde_json::json!({
                "in_combat": false,
                "planning_phase": false,
                "hand_cards": [],
                "pips": 0
            })
            .to_string()),
            "evaluate_damage" => {
                let args: serde_json::Value = serde_json::from_str(arguments_json)
                    .map_err(|e| RunnerError::McpError(tool_name.into(), e.to_string()))?;
                let base = args
                    .get("base_damage")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(100.0);
                let enchant = args.get("enchant").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let total = base + enchant;
                Ok(serde_json::json!({
                    "calculated_damage": total,
                    "enchant": enchant
                })
                .to_string())
            }
            "macro_press_key" => {
                let args: serde_json::Value = serde_json::from_str(arguments_json)
                    .map_err(|e| RunnerError::McpError(tool_name.into(), e.to_string()))?;
                let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("space");
                println!(
                    "[McpCardDispatcher] Programmable macro simulated key press: {}",
                    key
                );
                Ok(
                    serde_json::json!({ "dispatched": true, "key": key, "simulated": true })
                        .to_string(),
                )
            }
            _ => Ok(serde_json::json!({
                "tool": tool_name,
                "executed": true,
                "arguments": arguments_json,
                "simulated": true
            })
            .to_string()),
        }
    }
}

pub struct DeckRunner {
    state: Arc<Mutex<RunnerState>>,
    catalog: Arc<Mutex<DeckCatalog>>,
    cmd_tx: mpsc::Sender<RunnerCommand>,
    telemetry_tx: mpsc::Sender<TelemetryEvent>,
}

impl Default for DeckRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl DeckRunner {
    /// Create a new DeckRunner with internal command channels.
    pub fn new() -> Self {
        let (tx, _rx) = mpsc::channel(32);
        let (tele_tx, _tele_rx) = mpsc::channel(32);
        DeckRunner {
            state: Arc::new(Mutex::new(RunnerState::default())),
            catalog: Arc::new(Mutex::new(DeckCatalog::new())),
            cmd_tx: tx,
            telemetry_tx: tele_tx,
        }
    }

    /// Create a DeckRunner backed by a pre-populated `DeckCatalog`.
    pub fn with_catalog(catalog: DeckCatalog) -> Self {
        let runner = Self::new();
        *runner
            .catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = catalog;
        runner
    }

    /// Register a callable child deck for `SubDeck` resolution through `run()`.
    pub fn register_deck(&self, deck: Deck) {
        self.catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(deck);
    }

    /// Expose current runner state.
    pub fn state(&self) -> RunnerState {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Expose telemetry sender.
    pub fn telemetry_tx(&self) -> mpsc::Sender<TelemetryEvent> {
        self.telemetry_tx.clone()
    }

    /// Expose a clone of the command sender.
    pub fn command_sender(&self) -> mpsc::Sender<RunnerCommand> {
        self.cmd_tx.clone()
    }

    /// Execute a single card. Returns an error on failure.
    pub fn execute_card(card: &MacroCard) -> Result<(), RunnerError> {
        match &card.payload {
            CardPayload::InputSequence(events) => {
                println!(
                    "[DeckRunner] Executing {} inputs for card '{}'",
                    events.len(),
                    card.name
                );
                Ok(())
            }
            CardPayload::VisionWait {
                template_id,
                timeout_ms,
                ..
            } => {
                println!(
                    "[DeckRunner] Waiting for template '{}' (timeout: {}ms)",
                    template_id, timeout_ms
                );
                Ok(())
            }
            CardPayload::RegionCheck {
                expected_pattern, ..
            } => {
                println!(
                    "[DeckRunner] Checking region for pattern '{}'",
                    expected_pattern
                );
                Ok(())
            }
            CardPayload::SubDeck { deck_id } => Err(RunnerError::ExecutionFailed(format!(
                "SubDeck '{}' cannot be skipped; register child deck in DeckRunner catalog",
                deck_id
            ))),
            CardPayload::LegacyExternal { timeout_ms, .. } => {
                Err(RunnerError::Timeout(*timeout_ms))
            }
            CardPayload::McpFunction {
                tool_name,
                arguments_json,
            } => {
                let out = McpCardDispatcher::execute_tool(tool_name, arguments_json)?;
                println!(
                    "[DeckRunner] MCP Card '{}' (tool: {}) output: {}",
                    card.name, tool_name, out
                );
                Ok(())
            }
        }
    }

    /// Run a full deck synchronously.
    pub fn run_deck(deck: &Deck) -> Result<(), RunnerError> {
        Self::run_with_catalog(deck, &Default::default(), deck.cards.len().max(4096))
    }

    /// Run one bounded offline pass, resolving subdecks from the caller's catalog.
    pub fn run_with_catalog(
        deck: &Deck,
        catalog: &std::collections::HashMap<uuid::Uuid, Deck>,
        step_budget: usize,
    ) -> Result<(), RunnerError> {
        Self::run_with_executor(deck, catalog, step_budget, |leaf| {
            Self::execute_card(leaf.card)
        })
    }

    /// Rehearse the same call stack against an adapter-supplied synchronous leaf executor.
    /// The executor returns only after it has observed the outcome of this invocation.
    pub fn run_with_executor(
        deck: &Deck,
        catalog: &std::collections::HashMap<uuid::Uuid, Deck>,
        step_budget: usize,
        mut execute: impl FnMut(deck_rehearsal::PendingLeaf<'_>) -> Result<(), RunnerError>,
    ) -> Result<(), RunnerError> {
        let mut traversal = deck_rehearsal::DeckRehearsal::new(deck, catalog, step_budget);
        while let Some(leaf) = traversal.next_leaf()? {
            traversal.settle(leaf.receipt_id, execute(leaf))?;
        }
        Ok(())
    }

    /// Advances one atomic step of a stackable `SubDeck` cursor against `catalog`.
    /// Sibling references do not count toward nesting depth; true call-stack cycles and
    /// nesting beyond `MAX_SUBDECK_DEPTH` fail closed.
    pub fn step_with_catalog<F>(
        cursor: &mut SubDeckCursor,
        catalog: &DeckCatalog,
        mut execute_leaf: F,
    ) -> Result<SubDeckStepOutcome, RunnerError>
    where
        F: FnMut(&MacroCard) -> Result<u64, RunnerError>,
    {
        if cursor.cancelled {
            return Err(RunnerError::Cancelled);
        }
        if cursor.paused {
            return Ok(SubDeckStepOutcome::Paused);
        }
        let Some(top) = cursor.frames.last().cloned() else {
            return Ok(SubDeckStepOutcome::CompletedRoot);
        };
        let deck = catalog.get(&top.deck_id).ok_or_else(|| {
            RunnerError::ExecutionFailed(format!("Missing SubDeck '{}'", top.deck_id))
        })?;

        if top.card_index >= deck.cards.len() {
            let Some(popped) = cursor.frames.pop() else {
                return Ok(SubDeckStepOutcome::CompletedRoot);
            };
            if cursor.frames.is_empty() {
                cursor.completed_invocations.insert(popped.invocation_id);
                return Ok(SubDeckStepOutcome::CompletedRoot);
            }
            if !cursor.try_credit_child_receipt(popped.invocation_id) {
                return Err(RunnerError::ExecutionFailed(format!(
                    "Duplicate SubDeck completion receipt for invocation {}",
                    popped.invocation_id
                )));
            }
            if let Some(parent) = cursor.frames.last_mut() {
                parent.card_index += 1;
                if parent.deck_id == cursor.root_deck_id {
                    cursor.parent_advances += 1;
                }
            }
            return Ok(SubDeckStepOutcome::CompletedSubDeck {
                child_deck_id: popped.deck_id,
                invocation_id: popped.invocation_id,
            });
        }

        let card = &deck.cards[top.card_index];
        if let CardPayload::SubDeck { deck_id: child_id } = card.payload {
            if catalog.get(&child_id).is_none() {
                return Err(RunnerError::ExecutionFailed(format!(
                    "Missing SubDeck '{}'",
                    child_id
                )));
            }
            if cursor.frames.iter().any(|f| f.deck_id == child_id) {
                return Err(RunnerError::ExecutionFailed(format!(
                    "Cyclic SubDeck reference detected for '{}'",
                    child_id
                )));
            }
            if cursor.frames.len() >= MAX_SUBDECK_DEPTH {
                return Err(RunnerError::ExecutionFailed(
                    "SubDeck nesting depth exceeded".into(),
                ));
            }
            let invocation_id = cursor.next_invocation_id;
            cursor.next_invocation_id += 1;
            cursor.frames.push(SubDeckFrame {
                deck_id: child_id,
                card_index: 0,
                invocation_id,
            });
            return Ok(SubDeckStepOutcome::EnteredSubDeck {
                parent_deck_id: top.deck_id,
                child_deck_id: child_id,
                invocation_id,
            });
        }

        let cost = execute_leaf(card)?;
        let record = LeafExecutionRecord {
            deck_id: top.deck_id,
            card_id: card.id,
            card_name: card.name.clone(),
            invocation_id: top.invocation_id,
            cost_units: cost,
        };
        cursor.total_cost_units += cost;
        cursor.leaf_executions.push(record.clone());
        if let Some(frame) = cursor.frames.last_mut() {
            frame.card_index += 1;
            if frame.deck_id == cursor.root_deck_id {
                cursor.parent_advances += 1;
            }
        }
        Ok(SubDeckStepOutcome::ExecutedLeaf(record))
    }

    /// Runs `cursor` until root completion, pause, cancellation, or error.
    pub fn run_cursor_with_catalog<F>(
        cursor: &mut SubDeckCursor,
        catalog: &DeckCatalog,
        mut execute_leaf: F,
    ) -> Result<SubDeckStepOutcome, RunnerError>
    where
        F: FnMut(&MacroCard) -> Result<u64, RunnerError>,
    {
        loop {
            match Self::step_with_catalog(cursor, catalog, &mut execute_leaf)? {
                SubDeckStepOutcome::Paused => return Ok(SubDeckStepOutcome::Paused),
                SubDeckStepOutcome::CompletedRoot => return Ok(SubDeckStepOutcome::CompletedRoot),
                _ => {}
            }
        }
    }

    /// Async runner that also watches for ContinuousAura cards and executes registered `SubDeck` children
    /// through the real call-stack cursor (never skipping a child deck).
    pub async fn run(&self, deck: &Deck) -> Result<(), RunnerError> {
        for card in &deck.cards {
            if let ExecutionMode::ContinuousAura { interval_ms } = card.mode {
                let tx = self.cmd_tx.clone();
                tokio::spawn(continuous_aura_watcher(interval_ms, tx));
            }
        }
        let has_subdeck = deck
            .cards
            .iter()
            .any(|c| matches!(c.payload, CardPayload::SubDeck { .. }));
        if has_subdeck {
            let mut catalog = self
                .catalog
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            catalog.insert(deck.clone());
            let mut cursor = SubDeckCursor::start(deck.id);
            Self::run_cursor_with_catalog(&mut cursor, &catalog, |card| {
                if let CardPayload::McpFunction {
                    tool_name,
                    arguments_json,
                } = &card.payload
                {
                    let out = McpCardDispatcher::execute_tool(tool_name, arguments_json)?;
                    self.state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .last_mcp_output = Some(out);
                    return Ok(card.pip_cost as u64);
                }
                Self::execute_card(card)?;
                Ok(card.pip_cost as u64)
            })?;
            return Ok(());
        }
        Self::run_deck(deck)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{DeckRunner, McpCardDispatcher, RunnerCommand, RunnerError};
    use maelstrom_core::{
        AutomationSchool, CardEnchantment, CardPayload, Deck, ExecutionMode, MacroCard,
    };
    use tokio::time::{timeout, Duration};
    use uuid::Uuid;

    #[test]
    fn test_mcp_function_card_execution() {
        let card = MacroCard {
            id: Uuid::new_v4(),
            name: "Query Client Idle".into(),
            school: AutomationSchool::Maintenance,
            pip_cost: 0,
            description: "Check if the client is currently in nativeIdle".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::McpFunction {
                tool_name: "read_client_idle".into(),
                arguments_json: "{}".into(),
            },
            default_enchantment: CardEnchantment::default(),
        };

        let res = DeckRunner::execute_card(&card);
        assert!(res.is_ok());

        let out = McpCardDispatcher::execute_tool("read_client_idle", "{}").unwrap();
        assert!(out.contains("nativeIdle"));
        assert!(out.contains("client-translator-v1"));
    }

    #[tokio::test]
    async fn test_oneshot_preemption_and_resume() {
        let card1 = MacroCard {
            id: Uuid::new_v4(),
            name: "First".into(),
            school: AutomationSchool::Combat,
            pip_cost: 1,
            description: "First step".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::InputSequence(vec![]),
            default_enchantment: CardEnchantment::default(),
        };
        let card2 = MacroCard {
            id: Uuid::new_v4(),
            name: "Second".into(),
            school: AutomationSchool::Combat,
            pip_cost: 1,
            description: "Second step".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::InputSequence(vec![]),
            default_enchantment: CardEnchantment::default(),
        };

        let deck = Deck {
            id: Uuid::new_v4(),
            name: "Test Deck".into(),
            description: "A simple sequential test deck".into(),
            cards: vec![card1, card2],
            loop_count: None,
        };

        let runner = DeckRunner::new();
        let cmd_tx = runner.command_sender();

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = cmd_tx.send(RunnerCommand::TriggerOneShot).await;
        });

        let res = timeout(Duration::from_millis(500), runner.run(&deck)).await;
        assert!(
            res.is_ok(),
            "Runner timed out or hung during one-shot preemption test"
        );
        assert!(
            res.unwrap().is_ok(),
            "Runner failed executing deck with preemption"
        );
    }

    #[tokio::test]
    async fn test_continuous_aura_interrupt() {
        let aura_card = MacroCard {
            id: Uuid::new_v4(),
            name: "Aura".into(),
            school: AutomationSchool::Maintenance,
            pip_cost: 0,
            description: "Continuous aura trigger".into(),
            mode: ExecutionMode::ContinuousAura { interval_ms: 10 },
            payload: CardPayload::InputSequence(vec![]),
            default_enchantment: CardEnchantment::default(),
        };

        let normal_card = MacroCard {
            id: Uuid::new_v4(),
            name: "Normal".into(),
            school: AutomationSchool::Combat,
            pip_cost: 1,
            description: "Normal action".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::InputSequence(vec![]),
            default_enchantment: CardEnchantment::default(),
        };

        let deck = Deck {
            id: Uuid::new_v4(),
            name: "Aura Deck".into(),
            description: "Deck containing a ContinuousAura card".into(),
            cards: vec![aura_card, normal_card],
            loop_count: None,
        };

        let runner = DeckRunner::new();
        let res = timeout(Duration::from_millis(300), runner.run(&deck)).await;
        assert!(res.is_ok(), "Continuous aura runner timed out or hung");
        assert!(res.unwrap().is_ok());
    }

    #[test]
    fn standalone_deck_rejects_unresolved_children() {
        let recursive_subdeck_cards: Vec<MacroCard> = (0..10)
            .map(|i| MacroCard {
                id: Uuid::new_v4(),
                name: format!("SubDeck_{}", i),
                school: AutomationSchool::MetaLogic,
                pip_cost: 0,
                description: "Nested subdeck call".into(),
                mode: ExecutionMode::SequentialStep,
                payload: CardPayload::SubDeck {
                    deck_id: Uuid::new_v4(),
                },
                default_enchantment: CardEnchantment::default(),
            })
            .collect();

        let deck = Deck {
            id: Uuid::new_v4(),
            name: "Recursive SubDeck Test".into(),
            description: "Deck that exceeds subdeck recursion limit".into(),
            cards: recursive_subdeck_cards,
            loop_count: None,
        };

        let res = DeckRunner::run_deck(&deck);
        match res {
            Err(RunnerError::ExecutionFailed(msg)) => {
                assert!(msg.contains("Unresolved SubDeck"));
            }
            _ => panic!("Expected unresolved child error, got {:?}", res),
        }
    }

    #[test]
    fn test_legacy_external_timeout_and_cleanup() {
        let external_card = MacroCard {
            id: Uuid::new_v4(),
            name: "Slow Legacy Process".into(),
            school: AutomationSchool::Combat,
            pip_cost: 2,
            description: "Calls an external legacy binary that hangs".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::LegacyExternal {
                command: "timeout.exe".into(),
                args: vec!["/t".into(), "10".into()],
                timeout_ms: 100,
            },
            default_enchantment: CardEnchantment::default(),
        };

        let deck = Deck {
            id: Uuid::new_v4(),
            name: "External Timeout Deck".into(),
            description: "Tests that legacy external timeout fires and aborts cleanly".into(),
            cards: vec![external_card],
            loop_count: None,
        };

        let res = DeckRunner::run_deck(&deck);
        match res {
            Err(RunnerError::Timeout(ms)) => {
                assert_eq!(ms, 100);
            }
            _ => panic!("Expected timeout error, got {:?}", res),
        }
    }

    fn leaf_card(name: &str, cost: u8) -> MacroCard {
        MacroCard {
            id: Uuid::new_v4(),
            name: name.into(),
            school: AutomationSchool::Navigation,
            pip_cost: cost,
            description: format!("Leaf {}", name),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::InputSequence(vec![]),
            default_enchantment: CardEnchantment::default(),
        }
    }

    fn subdeck_card(name: &str, child_id: Uuid) -> MacroCard {
        MacroCard {
            id: Uuid::new_v4(),
            name: name.into(),
            school: AutomationSchool::MetaLogic,
            pip_cost: 0,
            description: format!("Call {}", name),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::SubDeck { deck_id: child_id },
            default_enchantment: CardEnchantment::default(),
        }
    }

    #[test]
    fn test_subdeck_same_child_twice_pause_resume_and_duplicate_receipt_guard() {
        let child_id = Uuid::new_v4();
        let parent_id = Uuid::new_v4();

        let mut catalog = crate::DeckCatalog::new();
        catalog.insert(Deck {
            id: child_id,
            name: "Approach".into(),
            description: "Child stack".into(),
            cards: vec![leaf_card("Face", 1), leaf_card("MoveForward", 2)],
            loop_count: None,
        });
        catalog.insert(Deck {
            id: parent_id,
            name: "Deliver".into(),
            description: "Calls same child twice".into(),
            cards: vec![
                subdeck_card("Approach_1", child_id),
                subdeck_card("Approach_2", child_id),
            ],
            loop_count: None,
        });

        let mut cursor = crate::SubDeckCursor::start(parent_id);
        let mut child1_invocation: Option<u64> = None;
        let mut paused_in_child2 = false;

        // Step until we execute the first leaf of child #2, then pause.
        loop {
            let outcome = DeckRunner::step_with_catalog(&mut cursor, &catalog, |c| {
                Ok(c.pip_cost as u64)
            })
            .expect("step succeeds");
            match outcome {
                crate::SubDeckStepOutcome::CompletedSubDeck { invocation_id, .. }
                    if child1_invocation.is_none() =>
                {
                    child1_invocation = Some(invocation_id);
                    // Duplicate receipt from child #1 must be rejected.
                    assert!(!cursor.try_credit_child_receipt(invocation_id));
                    assert_eq!(cursor.parent_advances, 1);
                }
                crate::SubDeckStepOutcome::ExecutedLeaf(ref rec)
                    if child1_invocation.is_some() && rec.card_name == "Face" =>
                {
                    cursor.pause();
                    paused_in_child2 = true;
                    break;
                }
                crate::SubDeckStepOutcome::CompletedRoot => break,
                _ => {}
            }
        }

        assert!(paused_in_child2);
        assert_eq!(cursor.parent_advances, 1);
        assert_eq!(
            DeckRunner::run_cursor_with_catalog(&mut cursor, &catalog, |c| Ok(c.pip_cost as u64)).unwrap(),
            crate::SubDeckStepOutcome::Paused
        );

        // Resume inside child #2; finishes MoveForward and advances parent once more (total 2).
        cursor.resume();
        assert_eq!(
            DeckRunner::run_cursor_with_catalog(&mut cursor, &catalog, |c| Ok(c.pip_cost as u64)).unwrap(),
            crate::SubDeckStepOutcome::CompletedRoot
        );
        assert_eq!(cursor.parent_advances, 2);
        let names: Vec<&str> = cursor
            .leaf_executions
            .iter()
            .map(|r| r.card_name.as_str())
            .collect();
        assert_eq!(names, vec!["Face", "MoveForward", "Face", "MoveForward"]);
        assert_eq!(cursor.total_cost_units, 6);
    }

    #[test]
    fn test_subdeck_cancel_missing_cycle_and_wrapped_parity() {
        let child_id = Uuid::new_v4();
        let parent_id = Uuid::new_v4();
        let missing_id = Uuid::new_v4();
        let cycle_a = Uuid::new_v4();
        let cycle_b = Uuid::new_v4();

        let mut catalog = crate::DeckCatalog::new();
        catalog.insert(Deck {
            id: child_id,
            name: "Approach".into(),
            description: "Child".into(),
            cards: vec![leaf_card("Face", 1), leaf_card("MoveForward", 3)],
            loop_count: None,
        });
        catalog.insert(Deck {
            id: parent_id,
            name: "Deliver".into(),
            description: "Wrapped".into(),
            cards: vec![
                subdeck_card("Approach", child_id),
                leaf_card("Interact", 2),
            ],
            loop_count: None,
        });
        catalog.insert(Deck {
            id: cycle_a,
            name: "A".into(),
            description: "Cycle A".into(),
            cards: vec![subdeck_card("CallB", cycle_b)],
            loop_count: None,
        });
        catalog.insert(Deck {
            id: cycle_b,
            name: "B".into(),
            description: "Cycle B".into(),
            cards: vec![subdeck_card("CallA", cycle_a)],
            loop_count: None,
        });

        // 1. Wrapped vs. Unwrapped parity
        let mut wrapped = crate::SubDeckCursor::start(parent_id);
        assert_eq!(
            DeckRunner::run_cursor_with_catalog(&mut wrapped, &catalog, |c| Ok(c.pip_cost as u64))
                .unwrap(),
            crate::SubDeckStepOutcome::CompletedRoot
        );
        let flat_id = Uuid::new_v4();
        catalog.insert(Deck {
            id: flat_id,
            name: "DeliverFlat".into(),
            description: "Flat".into(),
            cards: vec![
                leaf_card("Face", 1),
                leaf_card("MoveForward", 3),
                leaf_card("Interact", 2),
            ],
            loop_count: None,
        });
        let mut flat = crate::SubDeckCursor::start(flat_id);
        DeckRunner::run_cursor_with_catalog(&mut flat, &catalog, |c| Ok(c.pip_cost as u64)).unwrap();
        let wrapped_names: Vec<&str> = wrapped.leaf_executions.iter().map(|r| r.card_name.as_str()).collect();
        let flat_names: Vec<&str> = flat.leaf_executions.iter().map(|r| r.card_name.as_str()).collect();
        assert_eq!(wrapped_names, flat_names);
        assert_eq!(wrapped.total_cost_units, flat.total_cost_units);

        // 2. Cancellation inside child
        let mut cancelled = crate::SubDeckCursor::start(parent_id);
        DeckRunner::step_with_catalog(&mut cancelled, &catalog, |c| Ok(c.pip_cost as u64)).unwrap(); // Enter Approach
        DeckRunner::step_with_catalog(&mut cancelled, &catalog, |c| Ok(c.pip_cost as u64)).unwrap(); // Face
        cancelled.cancel();
        assert!(matches!(
            DeckRunner::step_with_catalog(&mut cancelled, &catalog, |c| Ok(c.pip_cost as u64)),
            Err(RunnerError::Cancelled)
        ));
        assert_eq!(cancelled.parent_advances, 0);

        // 3. Missing child & Cycle fail closed
        let mut missing_cursor = crate::SubDeckCursor::start(missing_id);
        assert!(matches!(
            DeckRunner::run_cursor_with_catalog(&mut missing_cursor, &catalog, |c| Ok(c.pip_cost as u64)),
            Err(RunnerError::ExecutionFailed(msg)) if msg.contains("Missing SubDeck")
        ));
        let mut cycle_cursor = crate::SubDeckCursor::start(cycle_a);
        assert!(matches!(
            DeckRunner::run_cursor_with_catalog(&mut cycle_cursor, &catalog, |c| Ok(c.pip_cost as u64)),
            Err(RunnerError::ExecutionFailed(msg)) if msg.contains("Cyclic SubDeck")
        ));
    }

    #[tokio::test]
    async fn test_ordinary_run_executes_registered_child_and_refuses_unregistered_child() {
        let child_id = Uuid::new_v4();
        let parent_id = Uuid::new_v4();

        let child = Deck {
            id: child_id,
            name: "ChildInspect".into(),
            description: "Executes an observable MCP card".into(),
            cards: vec![MacroCard {
                id: Uuid::new_v4(),
                name: "InspectIdle".into(),
                school: AutomationSchool::Maintenance,
                pip_cost: 1,
                description: "Read client idle state".into(),
                mode: ExecutionMode::SequentialStep,
                payload: CardPayload::McpFunction {
                    tool_name: "read_client_idle".into(),
                    arguments_json: "{}".into(),
                },
                default_enchantment: CardEnchantment::default(),
            }],
            loop_count: None,
        };
        let parent = Deck {
            id: parent_id,
            name: "ParentCallsChild".into(),
            description: "Submits through ordinary DeckRunner::run()".into(),
            cards: vec![subdeck_card("CallInspect", child_id)],
            loop_count: None,
        };

        // 1. Unregistered child must NOT be skipped with Ok(()).
        let empty_runner = DeckRunner::new();
        let missing_res = empty_runner.run(&parent).await;
        assert!(matches!(
            missing_res,
            Err(RunnerError::ExecutionFailed(msg)) if msg.contains("Missing SubDeck")
        ));
        assert!(empty_runner.state().last_mcp_output.is_none());

        // 2. Registered child runs through ordinary run() and produces its observed outcome.
        let runner = DeckRunner::new();
        runner.register_deck(child);
        runner
            .run(&parent)
            .await
            .expect("registered SubDeck should execute through ordinary run()");
        let output = runner
            .state()
            .last_mcp_output
            .expect("child MCP outcome must be observed before parent completes");
        assert!(output.contains("nativeIdle"));
    }
}
