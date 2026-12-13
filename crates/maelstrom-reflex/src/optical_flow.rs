//! `optical_flow`: Lucas-Kanade sparse optical flow & Shi-Tomasi feature tracking
//! (`optical-flow-lk`) for `FlowROI` stagnation detection and visual odometry.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.optical-flow",
        inputs: &["luma-frames"],
        outputs: &["flow-estimate"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use optical_flow_lk::{
    FloatDetectorContext, FloatImageView, FloatTrackerContext, ScoreThreshold, TrackParams,
    TrackStatus, DEFAULT_FB_THRESHOLD,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowMotionClass {
    /// Sufficient tracked corners with displacement >= threshold.
    Moving,
    /// Sufficient tracked corners with near-zero displacement (true wall/snag stagnation).
    StuckHighTexture,
    /// Too few trackable corners (flat sky/fog/solid surface) — never false-classify as wall-stuck.
    LowTextureUncertain,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpticalFlowEstimate {
    pub mean_dx: f32,
    pub mean_dy: f32,
    pub tracked_count: usize,
    pub stagnant: bool,
}

/// Classifies sparse Lucas-Kanade optical flow into `Moving`, `StuckHighTexture`, or
/// `LowTextureUncertain` (`PROP-DRIVE-01`), preventing flat/foggy frames from false-triggering
/// wall-stuck recovery.
pub fn classify_luma_flow(
    prev_luma: &[f32],
    next_luma: &[f32],
    width: u32,
    height: u32,
    stagnant_threshold_px: f32,
    min_tracked_features: usize,
) -> Result<(OpticalFlowEstimate, FlowMotionClass), String> {
    let est = estimate_luma_flow(prev_luma, next_luma, width, height, stagnant_threshold_px)?;
    let min_feats = min_tracked_features.max(1);
    let class = if est.tracked_count < min_feats {
        FlowMotionClass::LowTextureUncertain
    } else if est.stagnant {
        FlowMotionClass::StuckHighTexture
    } else {
        FlowMotionClass::Moving
    };
    Ok((est, class))
}

/// Estimates sparse Lucas-Kanade optical flow between two `width x height` f32 luma frames.
pub fn estimate_luma_flow(
    prev_luma: &[f32],
    next_luma: &[f32],
    width: u32,
    height: u32,
    stagnant_threshold_px: f32,
) -> Result<OpticalFlowEstimate, String> {
    let prev = FloatImageView::new(prev_luma, width, height)
        .map_err(|e| format!("prev frame invalid: {e:?}"))?;
    let next = FloatImageView::new(next_luma, width, height)
        .map_err(|e| format!("next frame invalid: {e:?}"))?;

    let mut detector = FloatDetectorContext::new();
    let corners = detector.detect(prev, ScoreThreshold::absolute(0.001).with_relative(0.05), 3);
    if corners.is_empty() {
        return Ok(OpticalFlowEstimate {
            mean_dx: 0.0,
            mean_dy: 0.0,
            tracked_count: 0,
            stagnant: true,
        });
    }

    let prev_pts: Vec<(f32, f32)> = corners
        .iter()
        .take(64)
        .map(|c| (c.x as f32, c.y as f32))
        .collect();

    let mut tracker = FloatTrackerContext::new();
    tracker.prepare(prev, next, 3);
    let params = TrackParams {
        window_size: 9,
        max_iterations: 20,
        min_eigen_threshold: 1e-4,
    };
    let results = tracker.track_fb(&prev_pts, None, params, DEFAULT_FB_THRESHOLD);

    let mut sum_dx = 0.0f32;
    let mut sum_dy = 0.0f32;
    let mut count = 0usize;
    for (p, r) in prev_pts.iter().zip(results.iter()) {
        if r.status == TrackStatus::Tracked {
            sum_dx += r.pos.0 - p.0;
            sum_dy += r.pos.1 - p.1;
            count += 1;
        }
    }

    if count == 0 {
        return Ok(OpticalFlowEstimate {
            mean_dx: 0.0,
            mean_dy: 0.0,
            tracked_count: 0,
            stagnant: true,
        });
    }

    let mean_dx = sum_dx / count as f32;
    let mean_dy = sum_dy / count as f32;
    let mag = (mean_dx * mean_dx + mean_dy * mean_dy).sqrt();
    Ok(OpticalFlowEstimate {
        mean_dx,
        mean_dy,
        tracked_count: count,
        stagnant: mag < stagnant_threshold_px,
    })
}

use maelstrom_core::data_service::{Capability, CapabilityProvider};

/// Contract of `reflex.vision.optical-flow`: motion class of two luma frames.
pub struct ClassifyFlow;

/// Two same-sized f32 luma frames and the stagnation rules; frames are caller-supplied data.
pub struct FlowRequest<'a> {
    /// Earlier frame, row-major `width * height`.
    pub prev_luma: &'a [f32],
    /// Later frame, same size.
    pub next_luma: &'a [f32],
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Mean displacement in pixels below which the scene counts as stagnant.
    pub stagnant_threshold_px: f32,
    /// Fewest tracked corners for a confident verdict.
    pub min_tracked_features: usize,
}

impl Capability for ClassifyFlow {
    const ID: &'static str = "reflex.vision.optical-flow";
    type Request<'a> = FlowRequest<'a>;
    type Response = Result<(OpticalFlowEstimate, FlowMotionClass), String>;
}

/// Answers [`ClassifyFlow`] with [`classify_luma_flow`]; touches no capture source.
pub struct FlowClassifier;

impl CapabilityProvider<ClassifyFlow> for FlowClassifier {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, r: FlowRequest<'_>) -> Result<(OpticalFlowEstimate, FlowMotionClass), String> {
        classify_luma_flow(
            r.prev_luma,
            r.next_luma,
            r.width,
            r.height,
            r.stagnant_threshold_px,
            r.min_tracked_features,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lk_optical_flow_detects_static_vs_shifted_textured_frame() {
        let (w, h) = (32u32, 32u32);
        let mut prev = vec![0.0f32; (w * h) as usize];
        let mut next = vec![0.0f32; (w * h) as usize];

        for y in 0..h {
            for x in 0..w {
                let fx = x as f32;
                let fy = y as f32;
                let cx = 14.0f32;
                let cy = 14.0f32;
                prev[(y * w + x) as usize] = (-((fx - cx).powi(2) + (fy - cy).powi(2)) / 8.0).exp();
                let sx = 16.0f32;
                next[(y * w + x) as usize] = (-((fx - sx).powi(2) + (fy - cy).powi(2)) / 8.0).exp();
            }
        }

        let static_est = estimate_luma_flow(&prev, &prev, w, h, 0.25).expect("static flow");
        assert!(static_est.tracked_count > 0);
        assert!(static_est.stagnant, "identical frame must be stagnant");

        let moved_est = estimate_luma_flow(&prev, &next, w, h, 0.25).expect("shifted flow");
        assert!(moved_est.tracked_count > 0);
        assert!(
            !moved_est.stagnant,
            "2px shifted frame must not be stagnant"
        );
        assert!(
            moved_est.mean_dx > 1.0,
            "expected positive dx shift, got {}",
            moved_est.mean_dx
        );
    }

    #[test]
    fn flow_classifier_separates_stuck_high_texture_from_low_texture_fog() {
        let (w, h) = (32u32, 32u32);
        let mut textured = vec![0.0f32; (w * h) as usize];
        let mut shifted = vec![0.0f32; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let fx = x as f32;
                let fy = y as f32;
                textured[(y * w + x) as usize] =
                    (-((fx - 14.0).powi(2) + (fy - 14.0).powi(2)) / 8.0).exp();
                shifted[(y * w + x) as usize] =
                    (-((fx - 16.0).powi(2) + (fy - 14.0).powi(2)) / 8.0).exp();
            }
        }
        let flat_fog = vec![0.42f32; (w * h) as usize];

        let (_, stuck_cls) =
            classify_luma_flow(&textured, &textured, w, h, 0.25, 1).expect("stuck");
        assert_eq!(stuck_cls, FlowMotionClass::StuckHighTexture);

        let (_, moving_cls) =
            classify_luma_flow(&textured, &shifted, w, h, 0.25, 1).expect("moving");
        assert_eq!(moving_cls, FlowMotionClass::Moving);

        let (fog_est, fog_cls) =
            classify_luma_flow(&flat_fog, &flat_fog, w, h, 0.25, 1).expect("fog");
        assert_eq!(fog_est.tracked_count, 0);
        assert_eq!(fog_cls, FlowMotionClass::LowTextureUncertain);
    }
}
