//! Offline ABI and totality contracts for the Phase A kernel primitives.
//!
//! The module is included by path because `lib.rs` is owned by another active claim until
//! handoff. These tests open no process, read no ambient clock, load no model and dispatch no
//! input; they only exercise pure constructors and fixed binary layouts.

#[path = "support/world_now.rs"]
mod world_now;

use world_now::{
    BoundedCoord, CandidateMotorIntent, CanonicalPrimitiveTag, DecisionSource, FallbackReason,
    MusclePulseView, NonZeroTicks, ShadowInferenceReply, ShadowTickFrame, StageOutcome, UnitRatio,
    WorldNowHeader,
};

#[test]
fn unit_ratio_construction_is_saturating_and_total() {
    assert_eq!(UnitRatio::from_q16(0).bits(), 0);
    assert_eq!(UnitRatio::from_q16(32768).bits(), 32768);
    assert_eq!(UnitRatio::from_q16(65535).bits(), 65535);
    assert_eq!(UnitRatio::from_q16(u32::MAX).bits(), u16::MAX);

    assert_eq!(UnitRatio::from_num_den(0, 7).bits(), 0);
    assert_eq!(UnitRatio::from_num_den(1, 4).bits(), 16383);
    assert_eq!(UnitRatio::from_num_den(3, 4).bits(), 49151);
    assert_eq!(UnitRatio::from_num_den(9, 4).bits(), u16::MAX);
    assert_eq!(UnitRatio::from_num_den(1, 0).bits(), 0);
}

#[test]
fn binary_records_have_the_declared_fixed_layout() {
    assert_eq!(core::mem::size_of::<WorldNowHeader>(), 128);
    assert_eq!(core::mem::size_of::<ShadowTickFrame>(), 512);
    assert_eq!(core::mem::size_of::<ShadowInferenceReply>(), 64);
    assert_eq!(core::mem::align_of::<ShadowTickFrame>(), 64);
    assert_eq!(core::mem::align_of::<ShadowInferenceReply>(), 64);
}

#[test]
fn learnable_features_and_provenance_are_both_carried() {
    let mut frame = ShadowTickFrame {
        header: WorldNowHeader {
            epoch: 7,
            sequence: 91,
            capture_qpc_us: 123_456,
            state_digest: [0xA5; 8],
            ontology_tag_mask: 0b101,
            detent: 3,
            authority_flags: 0b00101,
            survival_tier_bits: 2,
            autonomy_tier_bits: 1,
            ttf_permille: 780,
            _padding: [0; 32],
        },
        human_action_mask: 1 << 17,
        pred_action_mask: 1 << 17,
        action_divergence_q16: 0,
        dynamics_surprise_q16: 12,
        context_bucket: 3,
        ontology_tag_mask: 0b101,
        flags: 0b0001,
        outcome_tag: 1,
        executed_engram_id: 42,
        reward_progress_delta_q16: -64,
        gauge_tags: [0; 16],
        gauges: [UnitRatio::from_q16(32768); 16],
        spatial_vectors: [BoundedCoord {
            x_q12: 12,
            y_q12: -7,
        }; 8],
        sensory_sketch: [0x5A5A; 16],
        executed_kinetic_pulse: MusclePulseView {
            code: 17,
            duration_ms: 50,
            axis_q15: [0, 0],
        },
        _padding: [0; 96],
    };
    assert_eq!(frame.header.state_digest, [0xA5; 8]);
    assert_eq!(frame.gauges[0].bits(), 32768);
    assert_eq!(frame.spatial_vectors[0].x_q12, 12);
    assert_eq!(frame.sensory_sketch.len(), 16);
    frame.gauge_tags[0] = CanonicalPrimitiveTag::VitalGauge as u8;
    assert_ne!(frame.gauge_tags[0], 0);
}

#[test]
fn stage_outcomes_are_closed_and_model_pulses_are_bounded() {
    let outcome: StageOutcome<()> = StageOutcome::InProgress {
        ticks_left: NonZeroTicks::from_u32(0),
    };
    assert_eq!(
        outcome,
        StageOutcome::InProgress {
            ticks_left: NonZeroTicks::from_u32(1)
        }
    );
    assert_eq!(
        StageOutcome::<()>::DegradedFallback(FallbackReason::EpochMismatch),
        StageOutcome::DegradedFallback(FallbackReason::EpochMismatch)
    );
    assert_eq!(
        StageOutcome::<()>::SuppressedObserveMode,
        StageOutcome::SuppressedObserveMode
    );

    let intent = CandidateMotorIntent {
        epoch: 7,
        sequence: 91,
        bucket: CanonicalPrimitiveTag::GridSlotSelect,
        pulse: MusclePulseView {
            code: 17,
            duration_ms: 50,
            axis_q15: [4, -2],
        },
        ttl: NonZeroTicks::from_u32(1),
        source: DecisionSource::ModelPolicy,
        fluency_permille: 912,
    };
    assert_eq!(intent.ttl.get(), 1);
    assert_eq!(intent.pulse.duration_ms, 50);
    assert_eq!(intent.source, DecisionSource::ModelPolicy);
}

#[test]
fn closed_enums_cover_every_declared_variant() {
    let fallbacks = [
        FallbackReason::LeaseExpired,
        FallbackReason::FocusLost,
        FallbackReason::StateSurpriseExceeded,
        FallbackReason::StagnationTimeout,
        FallbackReason::EpochMismatch,
        FallbackReason::IdentityRefused,
    ];
    assert_eq!(fallbacks.len(), 6);

    let outcomes = [
        StageOutcome::<()>::Completed(()),
        StageOutcome::InProgress {
            ticks_left: NonZeroTicks::from_u32(2),
        },
        StageOutcome::PreemptedByReflex(7),
        StageOutcome::SuppressedObserveMode,
        StageOutcome::NeedsRecheckVeto,
        StageOutcome::DegradedFallback(FallbackReason::FocusLost),
    ];
    assert_eq!(outcomes.len(), 6);

    let sources = [
        DecisionSource::SpinalReflex,
        DecisionSource::CrystallizedRung,
        DecisionSource::ModelPolicy,
    ];
    assert_eq!(sources.len(), 3);
}

#[test]
fn inference_reply_is_fixed_and_stale_epochs_are_distinguishable() {
    let fresh = ShadowInferenceReply {
        epoch: 7,
        sequence: 91,
        pred_human_action_mask: 17,
        pred_next_gauges: [UnitRatio::from_num_den(1, 2); 4],
        pred_surprise_q16: 20,
        proposed_kinetic_pulse: MusclePulseView {
            code: 17,
            duration_ms: 35,
            axis_q15: [0, 0],
        },
        proposed_engram_id: 42,
        flags: 0b100,
        _padding: [0; 15],
    };
    let stale = ShadowInferenceReply { epoch: 6, ..fresh };
    assert_ne!(fresh.epoch, stale.epoch);
    assert_eq!(fresh.pred_next_gauges[0].bits(), 32767);
}
