//! Offline truth-gate coverage for untrusted AI utility output.
//!
//! These tests pin the advisory-model safety boundary from `PROP-ORGANELLE-01`: an untrusted
//! model output is admitted only when deterministic substrate checks pass, and the model's own
//! reported confidence is telemetry, never an admission signal. No model is loaded, no inference
//! runs, and no process, window, capture, input or game state is touched.

use maelstrom_core::intelligence_ladder::{
    adjudicate_ai_utility_output, AiUtilityRole, TruthGateInput, TruthGateVerdict,
};

fn passing_input(confidence: f32) -> TruthGateInput {
    TruthGateInput {
        role: AiUtilityRole::Diagnose,
        reported_model_confidence: confidence,
        schema_valid: true,
        checksum_verified: true,
        conservation_bounds_ok: true,
        cycle_breaker_clear: true,
    }
}

#[test]
fn reported_confidence_never_changes_a_verdict() {
    // Quantized models emit miscalibrated confidence; even NaN must not perturb adjudication.
    for confidence in [0.0, 0.25, 0.5, 0.99, 1.0, f32::NAN] {
        assert_eq!(
            adjudicate_ai_utility_output(&passing_input(confidence)),
            TruthGateVerdict::AdmittedAsCandidate
        );

        let mut bad_checksum = passing_input(confidence);
        bad_checksum.checksum_verified = false;
        assert_eq!(
            adjudicate_ai_utility_output(&bad_checksum),
            TruthGateVerdict::RejectedChecksumMismatch
        );
    }
}

#[test]
fn every_ai_utility_role_requires_the_same_deterministic_checks() {
    for role in [
        AiUtilityRole::Synthesize,
        AiUtilityRole::Diagnose,
        AiUtilityRole::Compare,
        AiUtilityRole::HumanEdge,
    ] {
        let mut valid = passing_input(1.0);
        valid.role = role;
        assert_eq!(
            adjudicate_ai_utility_output(&valid),
            TruthGateVerdict::AdmittedAsCandidate
        );

        let mut missing_schema = valid;
        missing_schema.schema_valid = false;
        assert_eq!(
            adjudicate_ai_utility_output(&missing_schema),
            TruthGateVerdict::RejectedSchemaInvalid
        );

        let mut unbounded = valid;
        unbounded.conservation_bounds_ok = false;
        assert_eq!(
            adjudicate_ai_utility_output(&unbounded),
            TruthGateVerdict::RejectedConservationBounds
        );

        let mut halted = valid;
        halted.cycle_breaker_clear = false;
        assert_eq!(
            adjudicate_ai_utility_output(&halted),
            TruthGateVerdict::RejectedCycleBreakerHalt
        );
    }
}

#[test]
fn rejection_precedence_fails_closed() {
    // When several checks fail, the most fundamental invariant is reported first: cycle halt,
    // schema, checksum, then conservation. No combination falls through to admission.
    let mut all_failing = passing_input(1.0);
    all_failing.cycle_breaker_clear = false;
    all_failing.schema_valid = false;
    all_failing.checksum_verified = false;
    all_failing.conservation_bounds_ok = false;
    assert_eq!(
        adjudicate_ai_utility_output(&all_failing),
        TruthGateVerdict::RejectedCycleBreakerHalt
    );

    let mut no_schema = passing_input(1.0);
    no_schema.schema_valid = false;
    no_schema.checksum_verified = false;
    no_schema.conservation_bounds_ok = false;
    assert_eq!(
        adjudicate_ai_utility_output(&no_schema),
        TruthGateVerdict::RejectedSchemaInvalid
    );

    let mut no_checksum = passing_input(1.0);
    no_checksum.checksum_verified = false;
    no_checksum.conservation_bounds_ok = false;
    assert_eq!(
        adjudicate_ai_utility_output(&no_checksum),
        TruthGateVerdict::RejectedChecksumMismatch
    );

    let mut no_bounds = passing_input(1.0);
    no_bounds.conservation_bounds_ok = false;
    assert_eq!(
        adjudicate_ai_utility_output(&no_bounds),
        TruthGateVerdict::RejectedConservationBounds
    );
}
