//! `maelstrom-reflex`: Lightweight local policy inference and DAgger telemetry ring buffer.

pub mod audio_capture;
pub mod audio_reflex;
pub mod capture_service;
pub mod combat_hand_vision;
pub mod conjuration;
pub mod diego_vision;
pub mod flow_kinematics;
pub mod frame_ring;
pub mod inventory_lock_vision;
pub mod kinetic_bus;
pub mod loaned_frame_pool;
pub mod onnx_detector;
pub mod optical_flow;
pub mod pane_signature;
pub mod pane_subscription;
pub mod quest_arrow_detector;
pub mod reflex_coordinator;
pub mod replay_ring;
pub mod roi_perturbation;
pub mod simd_hdc;
pub mod target_tracker;
pub mod template_finder;
pub mod visual_reflex;

pub use capture_service::{
    AppropriatedCaptureBundle, AppropriatedPane, CaptureAppropriationRequest, CaptureService,
    CaptureServiceStats, CaptureViewSelection, PaneFidelity, ReducedFrame,
};
pub use combat_hand_vision::{inspect_combat_hand_slots, HandSlotObservation};
pub use frame_ring::{FrameRingConfig, FrameRingError, FrameSlot, SpatialFrameRing};
pub use pane_subscription::{
    BrokerMetrics, PaneDelivery, PaneSlice, PaneSubscription, PaneSubscriptionBroker, PixelFormat,
    RawCaptureFrame,
};
pub use reflex_coordinator::{ReflexCoordinator, ReflexCoordinatorConfig, ReflexCycleOutput};
pub use replay_ring::{
    InterventionReason, PolicyTransition, ReplayError, ReplayMetrics, TakeoverReplayRing,
};
pub use target_tracker::{
    evaluate_tracking_replay, ByteTrackAssociator, ByteTrackConfig, KalmanCv2D, TrackLifecycle,
    TrackedTarget, TrackingReplayReport, TrackingReplaySample,
};
pub use visual_reflex::{
    rgb_to_luminance, sample_slice_rgb, CombatUiDetector, CombatVisualState, DialogueVisualState,
    DialogueWindowDetector, GaugeKind, GaugeReading, GlobeGaugeEstimator, InteractPromptDetector,
    InteractPromptVisualState, LoadingScreenDetector, MotionMetric, PaneVisualObservation,
    VisualQuietEstimator, VisualReflexEngine,
};

use maelstrom_core::{ControlAction, Intent, ObservationFrame, PolicyController};

pub struct TakeoverReplayBuffer {
    ring: TakeoverReplayRing,
}

impl TakeoverReplayBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            ring: TakeoverReplayRing::new(capacity),
        }
    }

    pub fn record_takeover_tick(
        &self,
        intent: &Intent,
        obs: &ObservationFrame,
        action: &ControlAction,
    ) {
        let _ = self.ring.record(
            obs.timestamp_ms * 1000,
            intent.clone(),
            obs.clone(),
            None,
            action.clone(),
            1.0,
            InterventionReason::HumanTakeover,
        );
    }

    pub fn len(&self) -> usize {
        self.ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    pub fn ring(&self) -> &TakeoverReplayRing {
        &self.ring
    }
}

/// Baseline stub policy controller (safe fallback when no onnx model is loaded).
pub struct StubReflexPolicy {
    pub fixed_confidence: f32,
}

impl PolicyController for StubReflexPolicy {
    fn propose(&mut self, _intent: &Intent, _obs: &ObservationFrame) -> (ControlAction, f32) {
        (ControlAction::NoOp, self.fixed_confidence)
    }

    fn on_outcome(&mut self, _intent: &Intent, _succeeded: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn test_replay_buffer_records_ticks() {
        let buffer = TakeoverReplayBuffer::new(1024);
        assert!(buffer.is_empty());

        let intent = Intent {
            id: Uuid::new_v4(),
            card_id: Uuid::new_v4(),
            name: "Test Intent".into(),
            target_description: "Target".into(),
            required_confidence: 0.85,
        };
        let obs = ObservationFrame::default();
        let action = ControlAction::NoOp;

        buffer.record_takeover_tick(&intent, &obs, &action);
        assert_eq!(buffer.len(), 1);
    }
}
pub mod menu_controls;
