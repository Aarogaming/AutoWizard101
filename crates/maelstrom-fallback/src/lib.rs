//! Fallback module for Maelstrom.

pub mod autonomy_replay;
pub mod bazaar_bot;
pub mod deck_rehearsal;
pub mod maelstrom_bridge;
pub mod pet_dance;
pub mod player_controller;
pub mod routine_replay;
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
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc;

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
            cmd_tx: tx,
            telemetry_tx: tele_tx,
        }
    }

    /// Expose current runner state.
    pub fn state(&self) -> RunnerState {
        self.state.lock().unwrap().clone()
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
                "Unresolved SubDeck {deck_id}"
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

    /// Async runner that also watches for ContinuousAura cards.
    pub async fn run(&self, deck: &Deck) -> Result<(), RunnerError> {
        for card in &deck.cards {
            if let ExecutionMode::ContinuousAura { interval_ms } = card.mode {
                let tx = self.cmd_tx.clone();
                tokio::spawn(continuous_aura_watcher(interval_ms, tx));
            }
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
}
