//! Offline executive contract coverage for the already-landed kernel state machines.
//!
//! These tests prove target-context isolation, fail-closed character preservation,
//! canary rollback/graduation and limit-cycle masking. They open no process, use no
//! ambient clock, capture no input and dispatch no actions.

use maelstrom_core::executive_state::{
    LimitCycleWatchdog, PreservationPolicy, ProbationaryCanaryGate, TargetContextFence,
    TargetScopedFact,
};
use maelstrom_core::markov_troubleshooter::CanonicalStateKey;

fn fact(workspace: &str, target: &str, epoch: u64, key: &str, qpc: u64) -> TargetScopedFact {
    TargetScopedFact {
        workspace_id: workspace.to_string(),
        target_id: target.to_string(),
        target_epoch: epoch,
        fact_key: key.to_string(),
        capture_qpc_us: qpc,
        pipeline_age_us: 0,
        ratio_value: Some(0.5),
        text_value: None,
        source: "test".to_string(),
        confidence_permille: 1000,
        qualified: true,
    }
}

#[test]
fn target_fence_purges_facts_on_a_to_b_to_a_switch() {
    let mut fence = TargetContextFence::default();
    assert_eq!(
        fence.ingest_fact(fact("w101", "A", 0, "hp", 1)),
        Err(String::from("target context fence has no bound target"))
    );

    let epoch_a = fence.bind_target("w101", "A");
    assert_eq!(epoch_a, 1);
    fence
        .ingest_fact(fact("w101", "A", epoch_a, "hp", 100))
        .expect("A fact");
    assert!(fence
        .ingest_fact(fact("minecraft", "A", epoch_a, "hp", 101))
        .is_err());

    let epoch_b = fence.bind_target("minecraft", "B");
    assert!(epoch_b > epoch_a);
    assert!(fence
        .ingest_fact(fact("w101", "A", epoch_a, "hp", 100))
        .is_err());

    let epoch_a2 = fence.bind_target("w101", "A");
    assert!(epoch_a2 > epoch_b);
    assert!(fence
        .ingest_fact(fact("w101", "A", epoch_a, "hp", 100))
        .is_err());
    fence
        .ingest_fact(fact("w101", "A", epoch_a2, "hp", 200))
        .expect("A2 fact");
    // A delayed observation from the earlier A epoch must not overwrite newer A2 state.
    assert!(fence
        .ingest_fact(fact("w101", "A", epoch_a2, "hp", 50))
        .is_err());
    assert_eq!(fence.active_epoch(), epoch_a2);
    assert_eq!(fence.active_workspace_id(), "w101");
    assert_eq!(fence.active_target_id(), "A");
}

#[test]
fn preservation_policy_defaults_fail_closed() {
    let policy = PreservationPolicy::default();
    assert!(!policy.allow_snack_feeding);
    assert!(!policy.allow_client_restart);
    assert!(!policy.allow_currency_spend);
    assert!(policy.keep_out_enforced);
    assert!(policy.required_identity.is_none());
    assert_eq!(policy.min_currency_reserve, 0);
}

#[test]
fn canary_gate_reverts_on_regression_and_graduates_after_target_invocations() {
    let mut reverting = ProbationaryCanaryGate::new(1, 400, 10, 4);
    reverting.begin_probation(2);
    assert_eq!(reverting.record_invocation(900), (2, false));
    assert_eq!(reverting.record_invocation(900), (2, false));
    let (generation, rolled_back) = reverting.record_invocation(900);
    assert_eq!(generation, 1);
    assert!(rolled_back);

    let mut graduating = ProbationaryCanaryGate::new(1, 400, 10, 3);
    graduating.begin_probation(2);
    for _ in 0..3 {
        let (generation, graduated) = graduating.record_invocation(401);
        assert_eq!(generation, 2);
        assert!(!graduated);
    }
    let (generation, rolled_back) = graduating.record_invocation(402);
    assert_eq!(generation, 2);
    assert!(!rolled_back);
    // After graduation the gate is stable on generation 2; further samples stay there.
    assert_eq!(graduating.record_invocation(500), (2, false));
}

#[test]
fn limit_cycle_watchdog_masks_a_repeating_affordance_without_progress() {
    let mut watchdog = LimitCycleWatchdog::default();
    let state = CanonicalStateKey(7);
    let mut masked = None;
    for _ in 0..3 {
        masked = watchdog.observe_and_detect_livelock(state, 42, 0);
    }
    assert_eq!(masked, Some(42));

    let mut progressive = LimitCycleWatchdog::default();
    for index in 0..4 {
        assert_eq!(
            progressive.observe_and_detect_livelock(state, 9, index as u64),
            None
        );
    }
}
