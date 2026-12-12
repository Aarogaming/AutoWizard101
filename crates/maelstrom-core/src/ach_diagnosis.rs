#![forbid(unsafe_code)]
//! `ach_diagnosis`: Sub-millisecond Analysis of Competing Hypotheses (ACH)
//! matrix for diagnosing `CardWatchdog` trips without blind retries or VLM dumps.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.diagnosis.competing-hypotheses",
        inputs: &["sensor-evidence"],
        outputs: &["failure-hypothesis"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

use crate::predictive_rollout::PredictionFailureCause;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureHypothesis {
    /// H1: Geometry snag (wall/ledge).
    GeometrySnag,
    /// H2: Network lag / server rubber-banding.
    NetworkLag,
    /// H3: Unexpected modal popup or OS focus theft.
    ModalPopupOrFocusTheft,
    /// H4: Target despawned or objective already completed.
    TargetDespawnedOrDone,
}

impl FailureHypothesis {
    pub fn to_prediction_cause(self) -> PredictionFailureCause {
        match self {
            Self::GeometrySnag => PredictionFailureCause::ObstacleSnag,
            Self::NetworkLag => PredictionFailureCause::InputLatencyJitter,
            Self::ModalPopupOrFocusTheft => PredictionFailureCause::TerrainZFloorMismatch,
            Self::TargetDespawnedOrDone => PredictionFailureCause::StaleEntityTTL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct AchSensorEvidence {
    pub window_focused: bool,
    pub state_hash_surprise: bool,
    pub flow_stagnant: bool,
    pub audio_error_cue: bool,
    pub target_still_visible: bool,
    pub frame_latency_spike: bool,
}

/// Scores competing hypotheses strictly by diagnosticity (disconfirming evidence)
/// and returns the highest-likelihood cause in <1 ms.
pub fn diagnose_failure(ev: &AchSensorEvidence) -> FailureHypothesis {
    let mut scores = [
        (FailureHypothesis::GeometrySnag, 0i32),
        (FailureHypothesis::NetworkLag, 0i32),
        (FailureHypothesis::ModalPopupOrFocusTheft, 0i32),
        (FailureHypothesis::TargetDespawnedOrDone, 0i32),
    ];

    if !ev.window_focused || ev.state_hash_surprise || ev.audio_error_cue {
        scores[2].1 += 4; // H3 strong support
        scores[0].1 -= 2;
    }
    if ev.flow_stagnant && ev.window_focused && !ev.state_hash_surprise {
        scores[0].1 += 4; // H1 strong support
    }
    if ev.frame_latency_spike && !ev.flow_stagnant {
        scores[1].1 += 4; // H2 support
    }
    if !ev.target_still_visible
        && !ev.flow_stagnant
        && !ev.state_hash_surprise
        && !ev.frame_latency_spike
        && ev.window_focused
    {
        scores[3].1 += 4; // H4 support
    }

    scores
        .into_iter()
        .max_by_key(|(_, score)| *score)
        .map(|(h, _)| h)
        .unwrap_or(FailureHypothesis::GeometrySnag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ach_routes_each_failure_mode_deterministically() {
        assert_eq!(
            diagnose_failure(&AchSensorEvidence {
                window_focused: false,
                state_hash_surprise: true,
                ..Default::default()
            }),
            FailureHypothesis::ModalPopupOrFocusTheft
        );
        assert_eq!(
            diagnose_failure(&AchSensorEvidence {
                window_focused: true,
                flow_stagnant: true,
                ..Default::default()
            }),
            FailureHypothesis::GeometrySnag
        );
        assert_eq!(
            diagnose_failure(&AchSensorEvidence {
                window_focused: true,
                frame_latency_spike: true,
                target_still_visible: true,
                ..Default::default()
            }),
            FailureHypothesis::NetworkLag
        );
        assert_eq!(
            diagnose_failure(&AchSensorEvidence {
                window_focused: true,
                target_still_visible: false,
                ..Default::default()
            }),
            FailureHypothesis::TargetDespawnedOrDone
        );
    }
}
