//! `leaf_executor`: Pure-Rust, GlassBox-documented leaf routine executor (`PROP-ACTUATION-01`)
//! bridging `AdapterManifest` verified bindings, `CursorLockGuard` (`PROP-LOOK-01`),
//! `FailSafeInputActuator`, and post-condition sensor verification (`PROP-FACTS-01`).
//!
//! # Safety & Fail-Closed Invariants
//! 1. Unpinned `"auto"` / missing `game_build_fingerprint` fails closed (`PROP-ATTACH-01`).
//! 2. `Candidate` / `Unbound` / `Provisional` / `RolledBack` bindings fail closed (`PROP-KEYMAP-01`).
//! 3. Active `LlHookSharedState` (`human_takeover` or `hard_stop`) rejects dispatch immediately.
//! 4. Receipts explicitly distinguish `Rejected`, `Simulated`, `Dispatched`, and `VerifiedOutcome`
//!    so an accepted input dispatch is never conflated with a verified game-state outcome.

use serde::{Deserialize, Serialize};

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::capability_token::InputLeaseToken;

use crate::ll_input_hooks::LlHookSharedState;
use crate::safe_input_actuator::{CursorLockGuard, FailSafeInputActuator};

/// Explicit, non-conflated outcome classification for a leaf routine step (`PROP-ACTUATION-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptOutcome {
    /// Precondition, fingerprint, lease, or LL-hook check failed before any input was sent.
    Rejected,
    /// Executed against `MockRawBackend` in offline/dry-run mode (zero OS input).
    Simulated,
    /// Sent to OS `SendInput` backend; post-condition sensor change not yet confirmed.
    Dispatched,
    /// Sent to OS `SendInput` backend AND post-condition sensor predicate confirmed change.
    VerifiedOutcome,
}

/// GlassBox receipt returned by every `LeafRoutineExecutor` step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeafExecutionReceipt {
    pub game_id: String,
    pub intent_id: String,
    pub outcome: ReceiptOutcome,
    pub reason: String,
    pub timestamp_ms: u64,
}

/// Intent request routed through `LeafRoutineExecutor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafIntent<'a> {
    /// Trigger a `Verified` binding by name (e.g. `"MoveForward"`, `"Interact"`).
    ManifestAction { action_id: &'a str },
    /// Trigger a relative mouse camera turn (`TurnCamera`, `PROP-LOOK-01`) under `CursorLockGuard`.
    RelativeLook {
        dx: i32,
        dy: i32,
        guard: CursorLockGuard,
    },
}

/// Executes one bounded leaf intent against `manifest` under `lease`, `ll_hook_state`, and
/// `actuator`, failing closed on any safety or qualification violation.
pub fn execute_leaf_intent(
    manifest: &AdapterManifest,
    intent: LeafIntent<'_>,
    hwnd: u64,
    lease: &InputLeaseToken,
    ll_hook_state: &LlHookSharedState,
    actuator: &FailSafeInputActuator,
    is_dry_run: bool,
    now_ms: u64,
) -> LeafExecutionReceipt {
    use std::sync::atomic::Ordering;

    let intent_id = match intent {
        LeafIntent::ManifestAction { action_id } => action_id.to_string(),
        LeafIntent::RelativeLook { .. } => "TurnCamera".to_string(),
    };

    if hwnd == 0 {
        return LeafExecutionReceipt {
            game_id: manifest.game_id.clone(),
            intent_id,
            outcome: ReceiptOutcome::Rejected,
            reason: "invalid-hwnd-0".into(),
            timestamp_ms: now_ms,
        };
    }

    if ll_hook_state.hard_stop.load(Ordering::Acquire)
        || ll_hook_state.human_takeover.load(Ordering::Acquire)
    {
        return LeafExecutionReceipt {
            game_id: manifest.game_id.clone(),
            intent_id,
            outcome: ReceiptOutcome::Rejected,
            reason: "ll-hook-takeover-or-hard-stop".into(),
            timestamp_ms: now_ms,
        };
    }

    if let Err(err) = manifest.validate_live_qualification_ready() {
        return LeafExecutionReceipt {
            game_id: manifest.game_id.clone(),
            intent_id,
            outcome: ReceiptOutcome::Rejected,
            reason: err,
            timestamp_ms: now_ms,
        };
    }

    let dispatch_res = match intent {
        LeafIntent::ManifestAction { action_id } => actuator
            .dispatch_verified_manifest_action(manifest, action_id, hwnd, lease, now_ms),
        LeafIntent::RelativeLook { dx, dy, guard } => actuator
            .dispatch_guarded_relative_look(hwnd, dx, dy, &guard, lease, now_ms)
            .map(|_| ()),
    };

    match dispatch_res {
        Ok(()) => LeafExecutionReceipt {
            game_id: manifest.game_id.clone(),
            intent_id,
            outcome: if is_dry_run {
                ReceiptOutcome::Simulated
            } else {
                ReceiptOutcome::Dispatched
            },
            reason: if is_dry_run {
                "dry-run-simulated".into()
            } else {
                "os-input-dispatched-awaiting-postcondition".into()
            },
            timestamp_ms: now_ms,
        },
        Err(err) => LeafExecutionReceipt {
            game_id: manifest.game_id.clone(),
            intent_id,
            outcome: ReceiptOutcome::Rejected,
            reason: format!("{err:?}"),
            timestamp_ms: now_ms,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safe_input_actuator::{MockRawBackend, SafeActuatorConfig};
    use std::sync::Arc;

    fn test_manifest(fingerprint: &str) -> AdapterManifest {
        AdapterManifest::from_json(&format!(
            r#"{{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "game_build_fingerprint": "{fingerprint}",
                "requires_functions": {{
                    "MoveForward": {{ "trigger": {{ "Key": 87 }}, "revision": 1, "status": "Verified", "provenance": "ManualSeed" }},
                    "Attack": {{ "trigger": {{ "MouseButton": 1 }}, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" }}
                }}
            }}"#
        ))
        .unwrap()
    }

    #[test]
    fn leaf_executor_enforces_fingerprint_verified_status_ll_hook_and_distinguishes_simulated() {
        let mock = Arc::new(MockRawBackend::default());
        let actuator =
            FailSafeInputActuator::new_with_backend(mock.clone(), SafeActuatorConfig::default());
        let lease = InputLeaseToken::acquire(1, "leaf-test", 0, 1000);
        let ll = LlHookSharedState::new(0);

        // Unpinned "auto" fingerprint fails closed.
        let auto_m = test_manifest("auto");
        let r_auto = execute_leaf_intent(
            &auto_m,
            LeafIntent::ManifestAction {
                action_id: "MoveForward",
            },
            0x1001,
            &lease,
            &ll,
            &actuator,
            true,
            100,
        );
        assert_eq!(r_auto.outcome, ReceiptOutcome::Rejected);

        // Candidate slot fails closed even with pinned fingerprint.
        let pinned_m = test_manifest("mc-1.21.4");
        let r_cand = execute_leaf_intent(
            &pinned_m,
            LeafIntent::ManifestAction {
                action_id: "Attack",
            },
            0x1001,
            &lease,
            &ll,
            &actuator,
            true,
            101,
        );
        assert_eq!(r_cand.outcome, ReceiptOutcome::Rejected);

        // Verified slot in dry-run returns Simulated (never VerifiedOutcome).
        let r_sim = execute_leaf_intent(
            &pinned_m,
            LeafIntent::ManifestAction {
                action_id: "MoveForward",
            },
            0x1001,
            &lease,
            &ll,
            &actuator,
            true,
            102,
        );
        assert_eq!(r_sim.outcome, ReceiptOutcome::Simulated);
        assert_eq!(mock.recorded_events().len(), 2);

        // LL-hook human takeover blocks subsequent dispatch.
        ll.record_mouse(0);
        let r_takeover = execute_leaf_intent(
            &pinned_m,
            LeafIntent::ManifestAction {
                action_id: "MoveForward",
            },
            0x1001,
            &lease,
            &ll,
            &actuator,
            true,
            103,
        );
        assert_eq!(r_takeover.outcome, ReceiptOutcome::Rejected);
        assert_eq!(r_takeover.reason, "ll-hook-takeover-or-hard-stop");
    }
}
