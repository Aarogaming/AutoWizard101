//! `optical_flow`: Lucas-Kanade sparse optical flow & Shi-Tomasi feature tracking
//! (`optical-flow-lk`) for `FlowROI` stagnation detection and visual odometry.

use optical_flow_lk::{
    FloatDetectorContext, FloatImageView, FloatTrackerContext, ScoreThreshold, TrackParams,
    TrackStatus, DEFAULT_FB_THRESHOLD,
};

#[derive(Debug, Clone, PartialEq)]
pub struct OpticalFlowEstimate {
    pub mean_dx: f32,
    pub mean_dy: f32,
    pub tracked_count: usize,
    pub stagnant: bool,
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
        assert!(!moved_est.stagnant, "2px shifted frame must not be stagnant");
        assert!(
            moved_est.mean_dx > 1.0,
            "expected positive dx shift, got {}",
            moved_est.mean_dx
        );
    }
}
