//! `routine_replay`: Offline trace replayer and structural verifier for `RoutineGraph`.
//!
//! # Safety and Offline Invariants (`docs/ROUTINE_GRAPHS.md`)
//! 1. Offline Determinism: Replays recorded JSONL session event streams against `RoutineRunner`.
//! 2. Zero Desktop Interaction: Never fabricates receipts, communicates with live processes,
//!    or accesses desktop/OS input actuators.
//! 3. Cryptographic Provenance: Computes SHA-256 digests of the routine graph, session manifest,
//!    and raw event stream for tamper-evident qualification reports.
//! 4. Bounded Execution: Enforces monotonic clock sequences, duplicate event ID rejection,
//!    and maximum payload size constraints.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.replay.routine",
        inputs: &["routine-graph", "session"],
        outputs: &["verification-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use crate::sha256::sha256_hex;

use maelstrom_core::routine_graph::{
    RoutineBinding, RoutineError, RoutineGraph, RoutineObservation, RoutineReceipt, RoutineRunner,
};

#[derive(Debug, Error)]
pub enum RoutineReplayError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Routine graph error: {0}")]
    Routine(#[from] RoutineError),
    #[error("Replay data invalid: {0}")]
    InvalidData(String),
}

/// Session manifest declaring metadata, binding, and events file pointer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionManifest {
    pub schema_version: i32,
    pub session_id: String,
    pub clock_origin: String,
    pub events_file: String,
    pub routine_binding: RoutineBinding,
}

/// Individual recorded session event in the JSONL stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub event_id: String,
    pub sequence: i32,
    pub time_ms: f64,
    pub kind: String,
    pub payload: serde_json::Value,
}

/// Structural verification report confirming graph validity without execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineStructuralVerificationReport {
    pub schema_version: i32,
    pub evidence_mode: String,
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routine_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_count: Option<usize>,
    pub referenced_actions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256_graph: Option<String>,
    pub desktop_dispatch_count: u32,
    pub live_qualified: bool,
}

/// Summary report of an offline routine replay execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineReplaySummary {
    pub schema_version: i32,
    pub routine_id: String,
    pub game_id: String,
    pub session_id: String,
    pub evidence_mode: String,
    pub completed: bool,
    pub stopped: bool,
    pub reason: Option<String>,
    pub desktop_dispatch_count: u32,
    pub live_qualified: bool,
    pub proposal_count: usize,
    pub receipt_count: usize,
    pub ignored_events: usize,
    pub sha256_graph: String,
    pub sha256_manifest: String,
    pub sha256_events: String,
    pub report_path: String,
}

/// Verifies routine graph structure and outputs a structural verification report.
pub fn verify_routine_structure(graph_json: &str) -> RoutineStructuralVerificationReport {
    let digest = sha256_hex(graph_json.as_bytes());
    match RoutineGraph::from_json(graph_json) {
        Ok(graph) => {
            let mut actions = Vec::new();
            for node in &graph.nodes {
                for edge in &node.edges {
                    if !actions.contains(&edge.action_id) {
                        actions.push(edge.action_id.clone());
                    }
                }
            }
            actions.sort();

            RoutineStructuralVerificationReport {
                schema_version: 1,
                evidence_mode: "structural-verification".into(),
                valid: true,
                diagnostic: None,
                routine_id: Some(graph.id),
                game_id: Some(graph.game_id),
                node_count: Some(graph.nodes.len()),
                referenced_actions: actions,
                sha256_graph: Some(digest),
                desktop_dispatch_count: 0,
                live_qualified: false,
            }
        }
        Err(err) => RoutineStructuralVerificationReport {
            schema_version: 1,
            evidence_mode: "structural-verification".into(),
            valid: false,
            diagnostic: Some(err.to_string()),
            routine_id: None,
            game_id: None,
            node_count: None,
            referenced_actions: Vec::new(),
            sha256_graph: Some(digest),
            desktop_dispatch_count: 0,
            live_qualified: false,
        },
    }
}

/// Verifies routine graph structure from a file and writes the report artifact.
pub fn verify_routine_structure_file<P1: AsRef<Path>, P2: AsRef<Path>>(
    graph_path: P1,
    report_path: P2,
) -> Result<bool, RoutineReplayError> {
    let graph_bytes = read_bounded_file(graph_path, 65_536)?;
    let graph_str = String::from_utf8(graph_bytes).map_err(|e| {
        RoutineReplayError::InvalidData(format!("Invalid UTF-8 in routine graph: {e}"))
    })?;

    let report = verify_routine_structure(&graph_str);
    let valid = report.valid;

    let json = serde_json::to_string_pretty(&report)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(report_path)?;
    file.write_all(json.as_bytes())?;

    Ok(valid)
}

/// Replays a session event stream against a routine graph entirely in-memory.
pub fn replay_routine_in_memory(
    graph: &RoutineGraph,
    manifest: &SessionManifest,
    event_lines: &[&str],
    graph_sha256: &str,
    manifest_sha256: &str,
    events_sha256: &str,
    report_path: &str,
) -> Result<(RoutineReplaySummary, serde_json::Value), RoutineReplayError> {
    let mut referenced_actions = Vec::new();
    for node in &graph.nodes {
        for edge in &node.edges {
            if !referenced_actions.contains(&edge.action_id.as_str()) {
                referenced_actions.push(edge.action_id.as_str());
            }
        }
    }

    let mut runner = RoutineRunner::new(
        graph.clone(),
        manifest.routine_binding.clone(),
        &referenced_actions,
        Some(manifest.session_id.clone()),
    )?;

    let mut trace = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut last_sequence = -1;
    let mut last_time = 0.0;
    let mut proposal_count = 0;
    let mut receipt_count = 0;
    let mut ignored_events = 0;

    for (line_idx, line) in event_lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.len() > 1_048_576 {
            return Err(RoutineReplayError::InvalidData(format!(
                "Session event at line {} exceeds 1MB limit",
                line_idx + 1
            )));
        }

        let event: SessionEvent = serde_json::from_str(trimmed).map_err(|e| {
            RoutineReplayError::InvalidData(format!("Invalid session event JSON: {e}"))
        })?;

        if event.event_id.trim().is_empty() {
            return Err(RoutineReplayError::InvalidData("Empty event_id".into()));
        }

        if seen_ids.len() >= 20_000 || !seen_ids.insert(event.event_id.clone()) {
            return Err(RoutineReplayError::InvalidData(format!(
                "Duplicate or excess event_id '{}'",
                event.event_id
            )));
        }

        if event.sequence <= last_sequence {
            return Err(RoutineReplayError::InvalidData(format!(
                "Out of order sequence {} (last was {})",
                event.sequence, last_sequence
            )));
        }
        last_sequence = event.sequence;

        if !event.time_ms.is_finite() || event.time_ms < last_time {
            return Err(RoutineReplayError::InvalidData(format!(
                "Time {} goes backward from last_time {}",
                event.time_ms, last_time
            )));
        }
        last_time = event.time_ms;

        let payload = &event.payload;
        if !payload.is_object() {
            return Err(RoutineReplayError::InvalidData(
                "Event payload must be a JSON object".into(),
            ));
        }

        if event.kind == "observation" || event.kind == "outcome" {
            if let Some(raw_obs) = payload.get("routine_observation") {
                let mut obs: RoutineObservation =
                    serde_json::from_value(raw_obs.clone()).map_err(|e| {
                        RoutineReplayError::InvalidData(format!("Invalid routine_observation: {e}"))
                    })?;

                obs.time_ms = event.time_ms;
                let decision = runner.observe(&obs);

                if decision.is_proposal() {
                    proposal_count += 1;
                }

                trace.push(serde_json::json!({
                    "event_id": event.event_id,
                    "time_ms": event.time_ms,
                    "scene": obs.scene,
                    "decision": decision,
                }));
            } else {
                ignored_events += 1;
            }
        } else if event.kind == "action_receipt" {
            if let Some(raw_rec) = payload.get("routine_receipt") {
                let mut rec: RoutineReceipt =
                    serde_json::from_value(raw_rec.clone()).map_err(|e| {
                        RoutineReplayError::InvalidData(format!("Invalid routine_receipt: {e}"))
                    })?;

                rec.time_ms = event.time_ms;
                runner.record_receipt(&rec);
                receipt_count += 1;

                trace.push(serde_json::json!({
                    "event_id": event.event_id,
                    "time_ms": event.time_ms,
                    "receipt": rec,
                    "status": {
                        "node_id": runner.current_node(),
                        "completed": runner.is_completed(),
                        "stopped": runner.is_stopped(),
                        "reason": runner.stop_reason(),
                    }
                }));
            } else {
                ignored_events += 1;
            }
        } else {
            ignored_events += 1;
        }
    }

    let completed = runner.is_completed();
    let stopped = runner.is_stopped();
    let reason = runner.stop_reason().map(String::from);

    let summary = RoutineReplaySummary {
        schema_version: 1,
        routine_id: graph.id.clone(),
        game_id: graph.game_id.clone(),
        session_id: manifest.session_id.clone(),
        evidence_mode: "labelled-state-replay".into(),
        completed,
        stopped,
        reason: reason.clone(),
        desktop_dispatch_count: 0,
        live_qualified: false,
        proposal_count,
        receipt_count,
        ignored_events,
        sha256_graph: graph_sha256.to_string(),
        sha256_manifest: manifest_sha256.to_string(),
        sha256_events: events_sha256.to_string(),
        report_path: report_path.to_string(),
    };

    let report_json = serde_json::json!({
        "schema_version": 1,
        "routine_id": graph.id,
        "game_id": graph.game_id,
        "session_id": manifest.session_id,
        "evidence_mode": "labelled-state-replay",
        "completed": completed,
        "stopped": stopped,
        "reason": reason,
        "desktop_dispatch_count": 0,
        "live_qualified": false,
        "proposal_count": proposal_count,
        "receipt_count": receipt_count,
        "ignored_events": ignored_events,
        "sha256_graph": graph_sha256,
        "sha256_manifest": manifest_sha256,
        "sha256_events": events_sha256,
        "trace": trace,
    });

    Ok((summary, report_json))
}

/// Executes an offline replay given paths to routine JSON, session manifest JSON, and output report.
pub fn replay_routine_session<P1: AsRef<Path>, P2: AsRef<Path>, P3: AsRef<Path>>(
    graph_path: P1,
    session_path: P2,
    report_path: P3,
) -> Result<RoutineReplaySummary, RoutineReplayError> {
    let graph_bytes = read_bounded_file(graph_path.as_ref(), 65_536)?;
    let graph_sha256 = sha256_hex(&graph_bytes);
    let graph_str = String::from_utf8(graph_bytes)
        .map_err(|e| RoutineReplayError::InvalidData(format!("Graph encoding error: {e}")))?;
    let graph = RoutineGraph::from_json(&graph_str)?;

    let manifest_bytes = read_bounded_file(session_path.as_ref(), 65_536)?;
    let manifest_sha256 = sha256_hex(&manifest_bytes);
    let manifest: SessionManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| RoutineReplayError::InvalidData(format!("Manifest parse error: {e}")))?;

    if manifest.schema_version != 1 {
        return Err(RoutineReplayError::InvalidData(format!(
            "Unsupported session manifest schema_version {}",
            manifest.schema_version
        )));
    }

    let manifest_dir = session_path
        .as_ref()
        .parent()
        .unwrap_or_else(|| Path::new("."));
    let events_path = manifest_dir.join(&manifest.events_file);

    let event_bytes = read_bounded_file(&events_path, 16 * 1024 * 1024)?;
    let events_sha256 = sha256_hex(&event_bytes);
    let events_str = String::from_utf8(event_bytes)
        .map_err(|e| RoutineReplayError::InvalidData(format!("Events encoding error: {e}")))?;

    let lines: Vec<&str> = events_str.lines().collect();

    let rep_path_str = report_path.as_ref().to_string_lossy().to_string();
    let (summary, report_json) = replay_routine_in_memory(
        &graph,
        &manifest,
        &lines,
        &graph_sha256,
        &manifest_sha256,
        &events_sha256,
        &rep_path_str,
    )?;

    let json_bytes = serde_json::to_vec_pretty(&report_json)?;
    let mut out_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(report_path.as_ref())?;
    out_file.write_all(&json_bytes)?;

    Ok(summary)
}

fn read_bounded_file<P: AsRef<Path>>(path: P, limit: usize) -> Result<Vec<u8>, RoutineReplayError> {
    let mut file = File::open(path)?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if buf.len() + n > limit {
            return Err(RoutineReplayError::InvalidData(format!(
                "File exceeds size limit of {} bytes",
                limit
            )));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::routine_graph::{RoutineEdge, RoutineNode};

    #[test]
    fn team_up_wait_replays_the_shared_native_sequence_without_input() {
        #[derive(Deserialize)]
        struct Step {
            frame: RoutineObservation,
            reason: String,
        }
        let steps: Vec<Step> = serde_json::from_str(include_str!(
            "../../../ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/TeamUp/passive-wait.json"
        ))
        .unwrap();
        let graph = RoutineGraph::from_json(include_str!(
            "../../../ProjectMaelstrom/ProjectMaelstrom/Resources/Routines/w101-wait-for-quest-party.json"
        ))
        .unwrap();
        let binding = RoutineBinding::new("client-A", "viewport-A", "quest-and-instance-A");
        let mut runner = RoutineRunner::new(graph, binding, &[], None).unwrap();
        assert_eq!(steps.len(), 10);
        for (index, step) in steps.iter().enumerate() {
            assert!(!step.frame.input_owned);
            let decision = runner.observe(&step.frame);
            assert_eq!(decision.reason, step.reason, "frame {index}");
            let last = index + 1 == steps.len();
            assert_eq!(decision.completed, last, "frame {index}");
            assert!(!decision.is_proposal(), "frame {index}");
            assert!(!decision.stopped, "frame {index}");
        }
        assert_eq!(runner.actions_dispatched(), 0);
    }

    fn sample_graph() -> RoutineGraph {
        RoutineGraph {
            schema_version: 1,
            id: "pet-dance-routine".into(),
            game_id: "w101".into(),
            start_node: "arena".into(),
            timeout_ms: 20_000.0,
            max_actions: 5,
            pause_scenes: vec!["loading".into()],
            observation_only: false,
            nodes: vec![
                RoutineNode {
                    id: "arena".into(),
                    edges: vec![RoutineEdge {
                        id: "edge-start".into(),
                        scene: "sigil_ready".into(),
                        action_id: "press_x".into(),
                        expected_scenes: vec!["menu_open".into()],
                        next_node: "menu".into(),
                        timeout_ms: 3000.0,
                        requires_control: false,
                        requires_outcome_binding: false,
                    }],
                    complete_scene: None,
                },
                RoutineNode {
                    id: "menu".into(),
                    edges: vec![RoutineEdge {
                        id: "edge-play".into(),
                        scene: "menu_open".into(),
                        action_id: "click_play".into(),
                        expected_scenes: vec!["gameplay".into()],
                        next_node: "done".into(),
                        timeout_ms: 4000.0,
                        requires_control: false,
                        requires_outcome_binding: true,
                    }],
                    complete_scene: None,
                },
                RoutineNode {
                    id: "done".into(),
                    edges: vec![],
                    complete_scene: Some("gameplay".into()),
                },
            ],
        }
    }

    #[test]
    fn test_verify_routine_structure_report() {
        let graph = sample_graph();
        let json = graph.to_json().unwrap();
        let report = verify_routine_structure(&json);

        assert!(report.valid);
        assert_eq!(report.routine_id.as_deref(), Some("pet-dance-routine"));
        assert_eq!(report.game_id.as_deref(), Some("w101"));
        assert_eq!(report.node_count, Some(3));
        assert_eq!(report.referenced_actions, vec!["click_play", "press_x"]);
        assert!(report.sha256_graph.is_some());
    }

    #[test]
    fn test_replay_in_memory_full_execution() {
        let graph = sample_graph();
        let manifest = SessionManifest {
            schema_version: 1,
            session_id: "test-sess-001".into(),
            clock_origin: "2026-11-24T00:00:00Z".into(),
            events_file: "events.jsonl".into(),
            routine_binding: RoutineBinding::new("target-w101", "geom-1080p", "visit-01"),
        };

        let event1 = serde_json::json!({
            "event_id": "ev-01",
            "sequence": 1,
            "time_ms": 100.0,
            "kind": "observation",
            "payload": {
                "routine_observation": {
                    "time_ms": 100.0,
                    "scene": "sigil_ready",
                    "binding": {
                        "target_id": "target-w101",
                        "geometry_id": "geom-1080p",
                        "context_id": "visit-01"
                    },
                    "fresh": true,
                    "target_ready": true,
                    "context_verified": true,
                    "input_owned": true,
                    "control_verified": true
                }
            }
        })
        .to_string();

        let event2 = serde_json::json!({
            "event_id": "ev-02",
            "sequence": 2,
            "time_ms": 150.0,
            "kind": "action_receipt",
            "payload": {
                "routine_receipt": {
                    "proposal_id": "test-sess-001/pet-dance-routine/1",
                    "action_id": "press_x",
                    "time_ms": 150.0,
                    "accepted": true,
                    "input_released": true
                }
            }
        })
        .to_string();

        let event3 = serde_json::json!({
            "event_id": "ev-03",
            "sequence": 3,
            "time_ms": 200.0,
            "kind": "observation",
            "payload": {
                "routine_observation": {
                    "time_ms": 200.0,
                    "scene": "menu_open",
                    "binding": {
                        "target_id": "target-w101",
                        "geometry_id": "geom-1080p",
                        "context_id": "visit-01"
                    },
                    "fresh": true,
                    "target_ready": true,
                    "context_verified": true,
                    "input_owned": true,
                    "control_verified": true
                }
            }
        })
        .to_string();

        let event4 = serde_json::json!({
            "event_id": "ev-04",
            "sequence": 4,
            "time_ms": 250.0,
            "kind": "action_receipt",
            "payload": {
                "routine_receipt": {
                    "proposal_id": "test-sess-001/pet-dance-routine/2",
                    "action_id": "click_play",
                    "time_ms": 250.0,
                    "accepted": true,
                    "input_released": true
                }
            }
        })
        .to_string();

        let event5 = serde_json::json!({
            "event_id": "ev-05",
            "sequence": 5,
            "time_ms": 300.0,
            "kind": "outcome",
            "payload": {
                "routine_observation": {
                    "time_ms": 300.0,
                    "scene": "gameplay",
                    "binding": {
                        "target_id": "target-w101",
                        "geometry_id": "geom-1080p",
                        "context_id": "visit-01"
                    },
                    "fresh": true,
                    "target_ready": true,
                    "context_verified": true,
                    "input_owned": true,
                    "control_verified": true,
                    "outcome_for_proposal_id": "test-sess-001/pet-dance-routine/2"
                }
            }
        })
        .to_string();

        let lines = vec![
            event1.as_str(),
            event2.as_str(),
            event3.as_str(),
            event4.as_str(),
            event5.as_str(),
        ];

        let (summary, report) = replay_routine_in_memory(
            &graph,
            &manifest,
            &lines,
            "hash-graph",
            "hash-manifest",
            "hash-events",
            "report.json",
        )
        .expect("Replay failed");

        assert!(summary.completed);
        assert!(!summary.stopped);
        assert_eq!(summary.proposal_count, 2);
        assert_eq!(summary.receipt_count, 2);
        assert_eq!(summary.ignored_events, 0);

        let trace = report["trace"].as_array().expect("Trace must be an array");
        assert_eq!(trace.len(), 5);
    }
}
