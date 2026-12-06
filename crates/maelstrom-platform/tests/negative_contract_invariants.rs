//! Integration verification of the four binding AutoWizard Negative Contract Invariants:
//! 1. TOCTOU Poll (Atomic Job Deduplication)
//! 2. Jitter Bounds (`±10%` Delta-Time Variance & Monotonic Backwards-Clock Rejection)
//! 3. Required-Var Exit Code `2` (Eager Config/Template Validation)
//! 4. OCR Degraded Mode (Deadline Circuit Breaker -> Non-Blocking `DegradedFallback`)

use std::collections::BTreeMap;

use maelstrom_core::negative_contracts::{
    AtomicTaskDeduplicator, BoundedJitterPoller, IngestVerdict, StrictTemplateValidator,
    ValidationExitCode, VisionAcquireOutcome, VisionCircuitBreaker, VisionSubsystemState,
};
use maelstrom_core::permission_floor::{PermissionActor, PermissionPolicy, PermissionVerdict};
use maelstrom_platform::mcp_host::MaelstromMcpServer;

#[test]
fn invariant_1_job_deduplication_is_atomic_without_toctou_double_queue() {
    let mut dedup = AtomicTaskDeduplicator::new(64);
    let sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    assert_eq!(dedup.ingest(sha), IngestVerdict::Queued);
    assert_eq!(dedup.active_queue_len(), 1);

    // Immediate duplicate presentation must never enqueue a second execution unit.
    assert_eq!(dedup.ingest(sha), IngestVerdict::Deduplicated);
    assert_eq!(dedup.active_queue_len(), 1);
}

#[test]
fn invariant_2_poll_jitter_stays_within_10pct_band_and_rejects_backwards_clock() {
    let base_ms = 100.0;
    let tolerance = 0.10;
    let mut poller = BoundedJitterPoller::new(base_ms, tolerance, 0xCAFE_BABE_1234_5678);

    let mut total_ms = 0.0;
    let mut sim_now = 1_000.0;
    assert_eq!(poller.record_monotonic_tick(sim_now), Ok(0.0));

    for _ in 0..100 {
        let delay = poller.next_delay_ms();
        assert!(
            delay >= base_ms * (1.0 - tolerance) && delay <= base_ms * (1.0 + tolerance),
            "delay {delay} fell outside ±10% band around {base_ms}"
        );
        sim_now += delay;
        total_ms += delay;
        assert!(poller.record_monotonic_tick(sim_now).is_ok());
    }

    let expected_total = base_ms * 100.0;
    let mean_drift_ratio = (total_ms - expected_total).abs() / expected_total;
    assert!(
        mean_drift_ratio < 0.05,
        "aggregate drift {mean_drift_ratio:.4} exceeded 5%"
    );

    // Simulated NTP / wall-clock jump backwards must fail closed without corrupting last_monotonic_ms.
    assert_eq!(
        poller.record_monotonic_tick(sim_now - 25.0),
        Err("monotonic_clock_regressed")
    );
    assert_eq!(poller.record_monotonic_tick(sim_now + 10.0), Ok(10.0));
}

#[test]
fn invariant_3_missing_required_template_variable_fails_fast_with_exit_code_2() {
    let template = "Style guide for {{TITLE}} using {{FRAMEWORK}} conventions.";
    let mut vars = BTreeMap::new();
    vars.insert("TITLE".to_string(), "Maelstrom".to_string());

    let err = StrictTemplateValidator::render_safe(template, &vars)
        .expect_err("missing FRAMEWORK must fail");
    assert_eq!(err.exit_code, ValidationExitCode::ConfigUsageError);
    assert_eq!(err.exit_code as i32, 2);
    assert_eq!(err.kind, "missing_required_var");
    assert_eq!(err.variable_name, "FRAMEWORK");

    vars.insert("FRAMEWORK".to_string(), "Rust-GlassBox".to_string());
    let rendered = StrictTemplateValidator::render_safe(template, &vars).expect("complete vars");
    assert_eq!(
        rendered,
        "Style guide for Maelstrom using Rust-GlassBox conventions."
    );
}

#[test]
fn invariant_4_ocr_timeout_trips_vision_circuit_breaker_to_degraded_fallback() {
    let mut breaker = VisionCircuitBreaker::new(5_000.0, 3, 2);
    assert_eq!(breaker.state(), VisionSubsystemState::Nominal);

    // Stalled 5.0s OCR attempt trips breaker immediately to Degraded without hanging.
    let res = breaker.observe_ocr_attempt(5_050.0, false);
    assert_eq!(res, VisionAcquireOutcome::TimeoutTripped);
    assert_eq!(breaker.state(), VisionSubsystemState::Degraded);
    assert_eq!(
        breaker.acquire_frame_fallback(),
        VisionAcquireOutcome::DegradedFallback
    );

    // Single healthy probe does not prematurely clear Degraded; two sustained probes restore Nominal.
    assert_eq!(
        breaker.observe_ocr_attempt(18.0, true),
        VisionAcquireOutcome::PrimaryOcr
    );
    assert_eq!(breaker.state(), VisionSubsystemState::Degraded);
    assert_eq!(
        breaker.observe_ocr_attempt(16.0, true),
        VisionAcquireOutcome::PrimaryOcr
    );
    assert_eq!(breaker.state(), VisionSubsystemState::Nominal);
}

#[test]
fn mcp_server_enforces_immutable_floor_denied_actions() {
    let mcp = MaelstromMcpServer::new(vec![]);
    let policy = PermissionPolicy::default_runtime_policy().expect("policy");
    assert!(mcp.authorize_tool("crown_shop_purchase").is_err());
    assert_eq!(
        mcp.evaluate_action_policy(&PermissionActor::Human, "packet_inject", &policy),
        PermissionVerdict::Deny
    );
}
