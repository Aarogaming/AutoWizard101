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

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::capability_token::InputLeaseToken;

use crate::adapter_sensors::SensorFactValue;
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
        LeafIntent::ManifestAction { action_id } => {
            actuator.dispatch_verified_manifest_action(manifest, action_id, hwnd, lease, now_ms)
        }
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

/// Converts a pure-pursuit heading error into a relative mouse X delta (`PROP-LOOK-01`).
///
/// Owns arithmetic only: it reads no frame, lease or host state and dispatches nothing.
/// Sign convention: `angle_error_rad > 0` means the target lies to the left, so the
/// mouse delta is negative (standard pointer-lock FPS camera direction).
/// `px_per_deg` is a per-workspace calibration (`PhysicsConstants::px_per_deg`,
/// default 6.5 px/deg as a spatial quantum), not a universal constant; it must
/// be verified against the pinned game build before promotion.
/// Fails closed on non-finite error, non-finite/non-positive gain, or step <= 0.
/// Clamping to `max_step_px` prevents a single tick from spinning the camera.
pub fn steering_error_to_relative_look_dx(
    angle_error_rad: f64,
    px_per_deg: f64,
    max_step_px: i32,
) -> Result<i32, String> {
    if !angle_error_rad.is_finite() {
        return Err("non-finite-angle-error".into());
    }
    if !px_per_deg.is_finite() || px_per_deg <= 0.0 {
        return Err("invalid-px-per-deg".into());
    }
    if max_step_px <= 0 {
        return Err("invalid-max-step-px".into());
    }
    let raw = -angle_error_rad.to_degrees() * px_per_deg;
    let rounded = raw.round();
    if !rounded.is_finite() {
        return Err("non-finite-mouse-delta".into());
    }
    let limit = max_step_px as f64;
    Ok(rounded.clamp(-limit, limit) as i32)
}

/// Expected sensor-fact transition proving a dispatched leaf action produced a real outcome
/// (`PROP-ACTUATION-01` + `PROP-FACTS-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PostconditionRule {
    RatioChanged { min_abs_delta: f64 },
    TextChanged,
    TextContains { needle: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostconditionSpec {
    pub fact_id: String,
    pub rule: PostconditionRule,
}

/// Evaluates whether `after` confirms `spec` relative to `before`, failing closed on `Unknown`
/// or missing facts.
pub fn evaluate_leaf_postcondition(
    before: &BTreeMap<String, SensorFactValue>,
    after: &BTreeMap<String, SensorFactValue>,
    spec: &PostconditionSpec,
) -> Result<String, String> {
    let after_val = after
        .get(&spec.fact_id)
        .ok_or_else(|| format!("missing-after-fact:{}", spec.fact_id))?;
    match &spec.rule {
        PostconditionRule::RatioChanged { min_abs_delta } => {
            let before_val = before
                .get(&spec.fact_id)
                .ok_or_else(|| format!("missing-before-fact:{}", spec.fact_id))?;
            match (before_val, after_val) {
                (SensorFactValue::Ratio(b), SensorFactValue::Ratio(a)) => {
                    let delta = (a - b).abs();
                    if delta >= *min_abs_delta {
                        Ok(format!("verified-ratio-delta:{delta:.4}"))
                    } else {
                        Err(format!(
                            "ratio-delta-too-small:{delta:.4}<{min_abs_delta:.4}"
                        ))
                    }
                }
                _ => Err("non-ratio-fact".into()),
            }
        }
        PostconditionRule::TextChanged => match (before.get(&spec.fact_id), after_val) {
            (Some(SensorFactValue::Text(b)), SensorFactValue::Text(a)) if b != a => {
                Ok(format!("verified-text-changed:{a}"))
            }
            (None, SensorFactValue::Text(a)) if !a.is_empty() => {
                Ok(format!("verified-text-appeared:{a}"))
            }
            _ => Err("text-unchanged-or-unknown".into()),
        },
        PostconditionRule::TextContains { needle } => match after_val {
            SensorFactValue::Text(a) if a.contains(needle.as_str()) => {
                Ok(format!("verified-text-contains:{needle}"))
            }
            _ => Err(format!("text-missing-needle:{needle}")),
        },
    }
}

/// Executes a leaf intent and only promotes `Dispatched` -> `VerifiedOutcome` when
/// `evaluate_leaf_postcondition` confirms the expected sensor transition.
pub fn execute_verified_leaf_step(
    manifest: &AdapterManifest,
    intent: LeafIntent<'_>,
    hwnd: u64,
    lease: &InputLeaseToken,
    ll_hook_state: &LlHookSharedState,
    actuator: &FailSafeInputActuator,
    before_facts: &BTreeMap<String, SensorFactValue>,
    after_facts: &BTreeMap<String, SensorFactValue>,
    postcondition: &PostconditionSpec,
    is_dry_run: bool,
    now_ms: u64,
) -> LeafExecutionReceipt {
    let mut receipt = execute_leaf_intent(
        manifest,
        intent,
        hwnd,
        lease,
        ll_hook_state,
        actuator,
        is_dry_run,
        now_ms,
    );
    if receipt.outcome == ReceiptOutcome::Dispatched {
        match evaluate_leaf_postcondition(before_facts, after_facts, postcondition) {
            Ok(msg) => {
                receipt.outcome = ReceiptOutcome::VerifiedOutcome;
                receipt.reason = msg;
            }
            Err(why) => {
                receipt.reason = format!("postcondition-unconfirmed:{why}");
            }
        }
    }
    receipt
}

/// One step in a bounded `execute_verified_leaf_sequence` routine.
#[derive(Debug, Clone, Copy)]
pub struct LeafStep<'a> {
    pub intent: LeafIntent<'a>,
    pub postcondition: Option<&'a PostconditionSpec>,
}

/// Executes an ordered sequence of `LeafStep`s, halting fail-closed on the first `Rejected`
/// step so unverified or interrupted routines never continue dispatching.
pub fn execute_verified_leaf_sequence(
    manifest: &AdapterManifest,
    steps: &[LeafStep<'_>],
    hwnd: u64,
    lease: &InputLeaseToken,
    ll_hook_state: &LlHookSharedState,
    actuator: &FailSafeInputActuator,
    before_facts: &BTreeMap<String, SensorFactValue>,
    after_facts: &BTreeMap<String, SensorFactValue>,
    is_dry_run: bool,
    start_ms: u64,
) -> Vec<LeafExecutionReceipt> {
    let mut receipts = Vec::with_capacity(steps.len());
    for (idx, step) in steps.iter().enumerate() {
        let ts = start_ms.saturating_add(idx as u64);
        let receipt = match step.postcondition {
            Some(spec) => execute_verified_leaf_step(
                manifest,
                step.intent,
                hwnd,
                lease,
                ll_hook_state,
                actuator,
                before_facts,
                after_facts,
                spec,
                is_dry_run,
                ts,
            ),
            None => execute_leaf_intent(
                manifest,
                step.intent,
                hwnd,
                lease,
                ll_hook_state,
                actuator,
                is_dry_run,
                ts,
            ),
        };
        let rejected = receipt.outcome == ReceiptOutcome::Rejected;
        receipts.push(receipt);
        if rejected {
            break;
        }
    }
    receipts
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

    #[test]
    fn postcondition_verification_promotes_only_when_sensor_confirms_change() {
        let mock = Arc::new(MockRawBackend::default());
        let actuator = FailSafeInputActuator::new_with_backend(mock, SafeActuatorConfig::default());
        let lease = InputLeaseToken::acquire(1, "post-test", 0, 1000);
        let ll = LlHookSharedState::new(0);
        let manifest = test_manifest("mc-1.21.4");
        let spec = PostconditionSpec {
            fact_id: "vital.hunger_ratio".into(),
            rule: PostconditionRule::RatioChanged { min_abs_delta: 0.1 },
        };

        let mut before = BTreeMap::new();
        before.insert("vital.hunger_ratio".into(), SensorFactValue::Ratio(0.4));
        let mut after_same = BTreeMap::new();
        after_same.insert("vital.hunger_ratio".into(), SensorFactValue::Ratio(0.4));

        // Unconfirmed postcondition stays Dispatched (never VerifiedOutcome).
        let r_unconfirmed = execute_verified_leaf_step(
            &manifest,
            LeafIntent::ManifestAction {
                action_id: "MoveForward",
            },
            0x1001,
            &lease,
            &ll,
            &actuator,
            &before,
            &after_same,
            &spec,
            false,
            200,
        );
        assert_eq!(r_unconfirmed.outcome, ReceiptOutcome::Dispatched);
        assert!(r_unconfirmed
            .reason
            .starts_with("postcondition-unconfirmed:"));

        let mut after_changed = BTreeMap::new();
        after_changed.insert("vital.hunger_ratio".into(), SensorFactValue::Ratio(0.75));
        let r_verified = execute_verified_leaf_step(
            &manifest,
            LeafIntent::ManifestAction {
                action_id: "MoveForward",
            },
            0x1001,
            &lease,
            &ll,
            &actuator,
            &before,
            &after_changed,
            &spec,
            false,
            201,
        );
        assert_eq!(r_verified.outcome, ReceiptOutcome::VerifiedOutcome);

        // Sequence halts fail-closed on the first Rejected step (Attack is Candidate).
        let seq = [
            LeafStep {
                intent: LeafIntent::ManifestAction {
                    action_id: "MoveForward",
                },
                postcondition: None,
            },
            LeafStep {
                intent: LeafIntent::ManifestAction {
                    action_id: "Attack",
                },
                postcondition: None,
            },
            LeafStep {
                intent: LeafIntent::ManifestAction {
                    action_id: "MoveForward",
                },
                postcondition: None,
            },
        ];
        let receipts = execute_verified_leaf_sequence(
            &manifest,
            &seq,
            0x1001,
            &lease,
            &ll,
            &actuator,
            &before,
            &after_changed,
            true,
            300,
        );
        assert_eq!(receipts.len(), 2);
        assert_eq!(receipts[0].outcome, ReceiptOutcome::Simulated);
        assert_eq!(receipts[1].outcome, ReceiptOutcome::Rejected);
    }

    #[test]
    fn steering_error_maps_to_signed_clamped_mouse_delta() {
        assert_eq!(
            steering_error_to_relative_look_dx(0.0, 6.5, 120).unwrap(),
            0
        );
        // Positive error means target-left -> negative mouse X, clamped to one step.
        assert_eq!(
            steering_error_to_relative_look_dx(1.0, 6.5, 120).unwrap(),
            -120
        );
        // Negative error means target-right -> positive mouse X.
        assert_eq!(
            steering_error_to_relative_look_dx(-0.1, 6.5, 120).unwrap(),
            37
        );
        assert!(steering_error_to_relative_look_dx(f64::NAN, 6.5, 120).is_err());
        assert!(steering_error_to_relative_look_dx(0.1, 0.0, 120).is_err());
        assert!(steering_error_to_relative_look_dx(0.1, 6.5, 0).is_err());
    }
}
