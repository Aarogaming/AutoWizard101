//! `target_tracker` (`PROP-TRACK-01`): Clean-room constant-velocity 2D Kalman filter
//! `(x, y, vx, vy)` paired with ByteTrack-style two-stage (high/low-confidence) detection
//! association for moving-target continuity and 1–2 frame capture-to-input lead prediction.
//!
//! # Architectural Role & Safety Boundary (`Facts ≠ Authority ≠ Actions`)
//! - **What it owns:** Bounded multi-target state estimation (`ByteTrackAssociator`, `KalmanCv2D`,
//!   `TrackedTarget`) over normalized or world-space `UiDetectionBox` observations, plus an offline
//!   occlusion + latency-jitter replay evaluator (`evaluate_tracking_replay`).
//! - **Why it exists:** Single-frame centroid chasing flickers or stalls whenever a moving target
//!   suffers 1–3 frames of partial occlusion/motion blur (confidence dipping from `0.85` to `0.25`)
//!   and lags behind moving targets by `v * capture_to_input_latency`. Two-stage ByteTrack keeps
//!   established tracks alive across low-confidence frames without spawning ghost tracks, while
//!   `KalmanCv2D::predict_ahead` supplies lead-compensated coordinates to `PurePursuit` /
//!   `SteeringCommand` with **no separate targeting actuator**.
//! - **Fail-closed invariants:**
//!   1. Non-finite (`NaN`/`±Inf`) or negative/zero `dt_s` inputs never corrupt state or covariance;
//!      invalid measurements are rejected and invalid `dt_s` falls back to zero-displacement coasting.
//!   2. Low-confidence detections (`low_conf_threshold <= conf < high_conf_threshold`) may only
//!      associate with existing tracks in Stage 2 and **never** spawn new tracks.
//!   3. Unmatched tracks coast for at most `max_coast_frames` (and unconfirmed `Tentative` tracks
//!      expire after 1 missed tick) so lost targets fail closed rather than drifting indefinitely.
//!   4. Active track table is hard-capped at `max_tracks` (`64` by default).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.track.targets",
        inputs: &["detections"],
        outputs: &["tracked-targets", "prediction"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::onnx_detector::UiDetectionBox;

/// ByteTrack Stage 1 primary confidence split (`conf >= 0.60` enters Stage 1 and can spawn tracks).
pub const DEFAULT_HIGH_CONF_THRESHOLD: f32 = 0.60;

/// ByteTrack Stage 2 partial-occlusion confidence floor (`0.15 <= conf < 0.60` enters Stage 2 only).
pub const DEFAULT_LOW_CONF_THRESHOLD: f32 = 0.15;

/// Minimum bounding-box Intersection-over-Union accepted during greedy track-to-detection matching.
pub const DEFAULT_MIN_IOU: f32 = 0.20;

/// Maximum normalized centroid Euclidean distance (`[0, 1]` viewport units) allowed when IoU is small
/// (e.g., fast small projectiles/reticles whose boxes cease overlapping between 60 Hz ticks).
pub const DEFAULT_MAX_CENTROID_DIST: f64 = 0.18;

/// Maximum consecutive unmatched frames a `Confirmed` track may coast (~66 ms at 60 Hz) before pruning.
pub const DEFAULT_MAX_COAST_FRAMES: u32 = 4;

/// Consecutive matched frames required before a `Tentative` track promotes to `Confirmed`.
pub const DEFAULT_MIN_HITS_TO_CONFIRM: u32 = 2;

/// Hard upper bound on simultaneous tracks held by `ByteTrackAssociator`.
pub const DEFAULT_MAX_TRACKS: usize = 64;

/// Variance multiplier applied to Stage 2 low-confidence updates so noisy occluded bounding boxes
/// preserve track continuity without jerking estimated velocity `(vx, vy)`.
pub const LOW_CONF_MEASUREMENT_NOISE_SCALE: f64 = 4.0;

/// Positive-definite floor on diagonal covariance entries (`p00`, `p11`) to prevent numerical collapse.
const COV_MIN_DIAGONAL: f64 = 1e-9;

/// Maximum forward lead prediction horizon (`0.25 s`, ~15 frames at 60 Hz) allowed by `predict_ahead`
/// so caller bugs cannot extrapolate unbounded ballistic coordinates across the screen.
pub const MAX_LEAD_HORIZON_S: f64 = 0.25;

/// Single-axis `[position, velocity]` Kalman filter with exact symmetric `2×2` covariance `[p00, p01, p11]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KalmanAxis1D {
    pub pos: f64,
    pub vel: f64,
    p00: f64,
    p01: f64,
    p11: f64,
}

impl KalmanAxis1D {
    /// Initializes a 1D constant-velocity axis at `initial_pos` with zero initial velocity.
    ///
    /// `initial_pos_var` and `initial_vel_var` are clamped to `COV_MIN_DIAGONAL`.
    /// hot_path
    pub fn new(initial_pos: f64, initial_pos_var: f64, initial_vel_var: f64) -> Self {
        let safe_pos = if initial_pos.is_finite() {
            initial_pos
        } else {
            0.0
        };
        let p00 = if initial_pos_var.is_finite() && initial_pos_var > COV_MIN_DIAGONAL {
            initial_pos_var
        } else {
            1e-3
        };
        let p11 = if initial_vel_var.is_finite() && initial_vel_var > COV_MIN_DIAGONAL {
            initial_vel_var
        } else {
            1.0
        };
        Self {
            pos: safe_pos,
            vel: 0.0,
            p00,
            p01: 0.0,
            p11,
        }
    }

    /// Constant-velocity time update `x_{k|k-1} = F x_{k-1}`, `P_{k|k-1} = F P_{k-1} F^T + Q`.
    /// hot_path
    pub fn predict(&mut self, dt_s: f64, q_pos: f64, q_vel: f64) {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        let dt = dt_s.min(1.0);
        let qp = if q_pos.is_finite() && q_pos >= 0.0 {
            q_pos
        } else {
            1e-4
        };
        let qv = if q_vel.is_finite() && q_vel >= 0.0 {
            q_vel
        } else {
            1e-2
        };

        self.pos += self.vel * dt;
        let next_p00 = self.p00 + 2.0 * dt * self.p01 + dt * dt * self.p11 + qp * dt;
        let next_p01 = self.p01 + dt * self.p11;
        let next_p11 = self.p11 + qv * dt;

        self.p00 = next_p00.max(COV_MIN_DIAGONAL);
        self.p01 = next_p01;
        self.p11 = next_p11.max(COV_MIN_DIAGONAL);
    }

    /// Position measurement update `z = H x + v` with `H = [1, 0]` and variance `meas_var`.
    /// hot_path
    pub fn update(&mut self, meas_pos: f64, meas_var: f64) -> bool {
        if !meas_pos.is_finite() || !meas_var.is_finite() || meas_var <= 0.0 {
            return false;
        }
        let r = meas_var.max(COV_MIN_DIAGONAL);
        let innovation = meas_pos - self.pos;
        let s = (self.p00 + r).max(COV_MIN_DIAGONAL);
        let k0 = self.p00 / s;
        let k1 = self.p01 / s;

        self.pos += k0 * innovation;
        self.vel += k1 * innovation;

        let prev_p00 = self.p00;
        let prev_p01 = self.p01;
        let prev_p11 = self.p11;

        self.p00 = ((1.0 - k0) * prev_p00).max(COV_MIN_DIAGONAL);
        self.p01 = (1.0 - k0) * prev_p01;
        self.p11 = (prev_p11 - k1 * prev_p01).max(COV_MIN_DIAGONAL);
        true
    }

    /// Non-mutating forward extrapolation bounded by `[0.0, MAX_LEAD_HORIZON_S]`.
    /// hot_path
    pub fn predict_ahead(&self, lead_s: f64) -> f64 {
        if !lead_s.is_finite() || lead_s <= 0.0 {
            return self.pos;
        }
        let clamped = lead_s.min(MAX_LEAD_HORIZON_S);
        self.pos + self.vel * clamped
    }
}

/// Decoupled 2D constant-velocity Kalman filter `(x, y, vx, vy)` for target centroids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KalmanCv2D {
    pub x_axis: KalmanAxis1D,
    pub y_axis: KalmanAxis1D,
    pub process_noise_pos: f64,
    pub process_noise_vel: f64,
    pub measurement_var: f64,
}

impl KalmanCv2D {
    /// Creates a 2D constant-velocity filter anchored at `(x, y)` with sensible normalized-viewport
    /// process/measurement noise defaults (`q_pos = 1e-4`, `q_vel = 5e-2`, `r = 4e-4`).
    /// hot_path
    pub fn new(x: f64, y: f64) -> Self {
        Self {
            x_axis: KalmanAxis1D::new(x, 1e-3, 0.25),
            y_axis: KalmanAxis1D::new(y, 1e-3, 0.25),
            process_noise_pos: 1e-4,
            process_noise_vel: 5e-2,
            measurement_var: 4e-4,
        }
    }

    /// Overrides process and measurement noise parameters (non-positive/non-finite values ignored).
    pub fn with_noise(mut self, q_pos: f64, q_vel: f64, meas_var: f64) -> Self {
        if q_pos.is_finite() && q_pos > 0.0 {
            self.process_noise_pos = q_pos;
        }
        if q_vel.is_finite() && q_vel > 0.0 {
            self.process_noise_vel = q_vel;
        }
        if meas_var.is_finite() && meas_var > 0.0 {
            self.measurement_var = meas_var;
        }
        self
    }

    /// Advances both axes by `dt_s` seconds under constant-velocity kinematics.
    /// hot_path
    pub fn predict(&mut self, dt_s: f64) {
        self.x_axis
            .predict(dt_s, self.process_noise_pos, self.process_noise_vel);
        self.y_axis
            .predict(dt_s, self.process_noise_pos, self.process_noise_vel);
    }

    /// Incorporates a 2D centroid observation `(meas_x, meas_y)` scaled by `noise_scale` (`>= 1.0`
    /// for low-confidence detections).
    /// hot_path
    pub fn update_scaled(&mut self, meas_x: f64, meas_y: f64, noise_scale: f64) -> bool {
        if !meas_x.is_finite() || !meas_y.is_finite() {
            return false;
        }
        let scale = if noise_scale.is_finite() && noise_scale > 0.0 {
            noise_scale
        } else {
            1.0
        };
        let r = self.measurement_var * scale;
        let ok_x = self.x_axis.update(meas_x, r);
        let ok_y = self.y_axis.update(meas_y, r);
        ok_x && ok_y
    }

    /// Current filtered state `(x, y, vx, vy)`.
    /// hot_path
    pub fn state(&self) -> (f64, f64, f64, f64) {
        (
            self.x_axis.pos,
            self.y_axis.pos,
            self.x_axis.vel,
            self.y_axis.vel,
        )
    }

    /// Extrapolates `(x, y)` forward by `lead_s` seconds (capped at `MAX_LEAD_HORIZON_S`)
    /// to compensate capture-to-input pipeline latency.
    /// hot_path
    pub fn predict_ahead(&self, lead_s: f64) -> (f64, f64) {
        (
            self.x_axis.predict_ahead(lead_s),
            self.y_axis.predict_ahead(lead_s),
        )
    }
}

/// Lifecycle state of an individual ByteTrack target track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackLifecycle {
    /// Newly spawned from a Stage 1 high-confidence detection; awaiting confirmation hits.
    Tentative,
    /// Matched for `>= min_hits_to_confirm` frames and actively observed this tick.
    Confirmed,
    /// Previously `Confirmed`, currently coasting across an unmatched/occluded frame (`1..=max_coast_frames`).
    Coasting,
}

/// Candidate moving-target fact emitted by `ByteTrackAssociator`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedTarget {
    pub track_id: u64,
    pub class_id: usize,
    pub lifecycle: TrackLifecycle,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub width: f32,
    pub height: f32,
    pub confidence: f32,
    pub hits: u32,
    pub coast_frames: u32,
}

impl TrackedTarget {
    /// Computes lead-compensated `(x, y)` coordinates `lead_s` seconds ahead (bounded to `[0.0, MAX_LEAD_HORIZON_S]`).
    /// hot_path
    pub fn lead_position(&self, lead_s: f64) -> (f64, f64) {
        if !lead_s.is_finite() || lead_s <= 0.0 {
            return (self.x, self.y);
        }
        let dt = lead_s.min(MAX_LEAD_HORIZON_S);
        (self.x + self.vx * dt, self.y + self.vy * dt)
    }
}

/// Configuration for `ByteTrackAssociator`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ByteTrackConfig {
    pub high_conf_threshold: f32,
    pub low_conf_threshold: f32,
    pub min_iou: f32,
    pub max_centroid_dist: f64,
    pub max_coast_frames: u32,
    pub min_hits_to_confirm: u32,
    pub max_tracks: usize,
}

impl Default for ByteTrackConfig {
    fn default() -> Self {
        Self {
            high_conf_threshold: DEFAULT_HIGH_CONF_THRESHOLD,
            low_conf_threshold: DEFAULT_LOW_CONF_THRESHOLD,
            min_iou: DEFAULT_MIN_IOU,
            max_centroid_dist: DEFAULT_MAX_CENTROID_DIST,
            max_coast_frames: DEFAULT_MAX_COAST_FRAMES,
            min_hits_to_confirm: DEFAULT_MIN_HITS_TO_CONFIRM,
            max_tracks: DEFAULT_MAX_TRACKS,
        }
    }
}

#[derive(Debug, Clone)]
struct TrackSlot {
    track_id: u64,
    class_id: usize,
    lifecycle: TrackLifecycle,
    filter: KalmanCv2D,
    width: f32,
    height: f32,
    confidence: f32,
    hits: u32,
    coast_frames: u32,
}

impl TrackSlot {
    fn to_public(&self) -> TrackedTarget {
        let (x, y, vx, vy) = self.filter.state();
        TrackedTarget {
            track_id: self.track_id,
            class_id: self.class_id,
            lifecycle: self.lifecycle,
            x,
            y,
            vx,
            vy,
            width: self.width,
            height: self.height,
            confidence: self.confidence,
            hits: self.hits,
            coast_frames: self.coast_frames,
        }
    }

    fn predicted_box(&self) -> UiDetectionBox {
        let (x, y, _, _) = self.filter.state();
        UiDetectionBox {
            class_id: self.class_id,
            cx: x as f32,
            cy: y as f32,
            width: self.width,
            height: self.height,
            confidence: self.confidence,
        }
    }
}

/// Computes Intersection-over-Union (`[0.0, 1.0]`) between two center-anchored `UiDetectionBox` boxes.
/// hot_path
pub fn detection_iou(a: &UiDetectionBox, b: &UiDetectionBox) -> f32 {
    if a.width <= 0.0 || a.height <= 0.0 || b.width <= 0.0 || b.height <= 0.0 {
        return 0.0;
    }
    let a_x0 = a.cx - 0.5 * a.width;
    let a_y0 = a.cy - 0.5 * a.height;
    let a_x1 = a.cx + 0.5 * a.width;
    let a_y1 = a.cy + 0.5 * a.height;

    let b_x0 = b.cx - 0.5 * b.width;
    let b_y0 = b.cy - 0.5 * b.height;
    let b_x1 = b.cx + 0.5 * b.width;
    let b_y1 = b.cy + 0.5 * b.height;

    let inter_w = (a_x1.min(b_x1) - a_x0.max(b_x0)).max(0.0);
    let inter_h = (a_y1.min(b_y1) - a_y0.max(b_y0)).max(0.0);
    let inter_area = inter_w * inter_h;
    if inter_area <= 0.0 {
        return 0.0;
    }
    let union_area = a.width * a.height + b.width * b.height - inter_area;
    if union_area <= 0.0 || !union_area.is_finite() {
        0.0
    } else {
        (inter_area / union_area).clamp(0.0, 1.0)
    }
}

/// ByteTrack two-stage multi-target associator with per-track `KalmanCv2D` state estimation.
#[derive(Debug, Clone)]
pub struct ByteTrackAssociator {
    config: ByteTrackConfig,
    tracks: Vec<TrackSlot>,
    next_track_id: u64,
}

impl Default for ByteTrackAssociator {
    fn default() -> Self {
        Self::new(ByteTrackConfig::default())
    }
}

impl ByteTrackAssociator {
    pub fn new(config: ByteTrackConfig) -> Self {
        let cap = config.max_tracks.clamp(1, 512);
        Self {
            config: ByteTrackConfig {
                max_tracks: cap,
                ..config
            },
            tracks: Vec::with_capacity(cap),
            next_track_id: 1,
        }
    }

    pub fn config(&self) -> &ByteTrackConfig {
        &self.config
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    /// Runs one predict + two-stage ByteTrack association step over `detections` after `dt_s` seconds.
    ///
    /// Returns all surviving tracks (`Tentative`, `Confirmed`, and `Coasting`). Callers driving
    /// actuation should prefer `confirmed_or_coasting_targets()` or `primary_target()`.
    pub fn update(&mut self, detections: &[UiDetectionBox], dt_s: f64) -> Vec<TrackedTarget> {
        // 1. Predict all existing tracks forward by dt_s.
        for slot in &mut self.tracks {
            slot.filter.predict(dt_s);
        }

        // 2. Partition valid finite detections into Stage 1 (high-conf) and Stage 2 (low-conf).
        let mut high_dets: Vec<UiDetectionBox> = Vec::new();
        let mut low_dets: Vec<UiDetectionBox> = Vec::new();
        for det in detections {
            if !det.cx.is_finite()
                || !det.cy.is_finite()
                || !det.width.is_finite()
                || !det.height.is_finite()
                || !det.confidence.is_finite()
            {
                continue;
            }
            if det.confidence >= self.config.high_conf_threshold {
                high_dets.push(*det);
            } else if det.confidence >= self.config.low_conf_threshold {
                low_dets.push(*det);
            }
        }

        let mut track_matched = vec![false; self.tracks.len()];
        let mut high_used = vec![false; high_dets.len()];

        // 3. Stage 1: Greedy best-affinity association between all tracks and high-confidence detections.
        self.associate_stage(&high_dets, &mut track_matched, &mut high_used, 1.0, false);

        // 4. Stage 2: Associate remaining confirmed/coasting tracks against low-confidence detections
        //    with inflated measurement noise so partial occlusions keep tracks alive smoothly.
        let mut low_used = vec![false; low_dets.len()];
        self.associate_stage(
            &low_dets,
            &mut track_matched,
            &mut low_used,
            LOW_CONF_MEASUREMENT_NOISE_SCALE,
            true,
        );

        // 5. Mark unmatched tracks as coasting and prune expired tracks fail-closed.
        let max_coast = self.config.max_coast_frames;
        let mut surviving = Vec::with_capacity(self.tracks.len());
        for (idx, mut slot) in self.tracks.drain(..).enumerate() {
            if track_matched[idx] {
                surviving.push(slot);
            } else {
                slot.coast_frames = slot.coast_frames.saturating_add(1);
                // Tentative tracks that miss their confirmation window expire immediately (<= 1 miss).
                let limit = match slot.lifecycle {
                    TrackLifecycle::Tentative => 0,
                    TrackLifecycle::Confirmed | TrackLifecycle::Coasting => max_coast,
                };
                if slot.coast_frames <= limit {
                    slot.lifecycle = TrackLifecycle::Coasting;
                    // Decay confidence slightly during coasting so fresh detections win ties.
                    slot.confidence *= 0.85;
                    surviving.push(slot);
                }
            }
        }
        self.tracks = surviving;

        // 6. Spawn new Tentative tracks ONLY from unmatched Stage 1 high-confidence detections.
        for (d_idx, det) in high_dets.iter().enumerate() {
            if high_used[d_idx] || self.tracks.len() >= self.config.max_tracks {
                continue;
            }
            let id = self.next_track_id;
            self.next_track_id = self.next_track_id.saturating_add(1);
            let lifecycle = if self.config.min_hits_to_confirm <= 1 {
                TrackLifecycle::Confirmed
            } else {
                TrackLifecycle::Tentative
            };
            self.tracks.push(TrackSlot {
                track_id: id,
                class_id: det.class_id,
                lifecycle,
                filter: KalmanCv2D::new(det.cx as f64, det.cy as f64),
                width: det.width.max(0.0),
                height: det.height.max(0.0),
                confidence: det.confidence,
                hits: 1,
                coast_frames: 0,
            });
        }

        self.tracks.iter().map(TrackSlot::to_public).collect()
    }

    /// Returns only confirmed or actively coasting tracks (excluding unconfirmed `Tentative` tracks).
    pub fn confirmed_or_coasting_targets(&self) -> Vec<TrackedTarget> {
        self.tracks
            .iter()
            .filter(|s| {
                matches!(
                    s.lifecycle,
                    TrackLifecycle::Confirmed | TrackLifecycle::Coasting
                )
            })
            .map(TrackSlot::to_public)
            .collect()
    }

    /// Selects the highest-priority confirmed/coasting target matching `class_filter` (`None` = any class).
    pub fn primary_target(&self, class_filter: Option<usize>) -> Option<TrackedTarget> {
        self.tracks
            .iter()
            .filter(|s| {
                matches!(
                    s.lifecycle,
                    TrackLifecycle::Confirmed | TrackLifecycle::Coasting
                ) && class_filter.map_or(true, |cid| s.class_id == cid)
            })
            .max_by(|a, b| {
                let rank_a = if a.lifecycle == TrackLifecycle::Confirmed {
                    1u8
                } else {
                    0u8
                };
                let rank_b = if b.lifecycle == TrackLifecycle::Confirmed {
                    1u8
                } else {
                    0u8
                };
                rank_a
                    .cmp(&rank_b)
                    .then_with(|| a.confidence.total_cmp(&b.confidence))
                    .then_with(|| a.hits.cmp(&b.hits))
            })
            .map(TrackSlot::to_public)
    }

    fn associate_stage(
        &mut self,
        dets: &[UiDetectionBox],
        track_matched: &mut [bool],
        det_used: &mut [bool],
        noise_scale: f64,
        confirmed_or_coasting_only: bool,
    ) {
        if dets.is_empty() || self.tracks.is_empty() {
            return;
        }
        loop {
            let mut best_pair: Option<(usize, usize, f64)> = None;
            for (t_idx, slot) in self.tracks.iter().enumerate() {
                if track_matched[t_idx] {
                    continue;
                }
                if confirmed_or_coasting_only && slot.lifecycle == TrackLifecycle::Tentative {
                    continue;
                }
                let pred = slot.predicted_box();
                for (d_idx, det) in dets.iter().enumerate() {
                    if det_used[d_idx] || det.class_id != slot.class_id {
                        continue;
                    }
                    let iou = detection_iou(&pred, det);
                    let dx = (det.cx as f64) - (pred.cx as f64);
                    let dy = (det.cy as f64) - (pred.cy as f64);
                    let dist = (dx * dx + dy * dy).sqrt();
                    if iou < self.config.min_iou && dist > self.config.max_centroid_dist {
                        continue;
                    }
                    let dist_affinity = if self.config.max_centroid_dist > 0.0 {
                        (1.0 - (dist / self.config.max_centroid_dist)).max(0.0)
                    } else {
                        0.0
                    };
                    let affinity = (iou as f64) + 0.5 * dist_affinity;
                    if best_pair.map_or(true, |(_, _, best_aff)| affinity > best_aff) {
                        best_pair = Some((t_idx, d_idx, affinity));
                    }
                }
            }

            let Some((t_idx, d_idx, _)) = best_pair else {
                break;
            };
            track_matched[t_idx] = true;
            det_used[d_idx] = true;

            let det = &dets[d_idx];
            let slot = &mut self.tracks[t_idx];
            slot.filter
                .update_scaled(det.cx as f64, det.cy as f64, noise_scale);
            slot.width = 0.7 * slot.width + 0.3 * det.width.max(0.0);
            slot.height = 0.7 * slot.height + 0.3 * det.height.max(0.0);
            slot.confidence = det.confidence;
            slot.hits = slot.hits.saturating_add(1);
            slot.coast_frames = 0;
            if slot.hits >= self.config.min_hits_to_confirm {
                slot.lifecycle = TrackLifecycle::Confirmed;
            }
        }
    }
}

/// One frame in an offline occlusion & latency-jitter tracking benchmark (`PROP-TRACK-01` evidence gate).
#[derive(Debug, Clone)]
pub struct TrackingReplaySample {
    /// Elapsed step duration since previous capture (`seconds`).
    pub dt_s: f64,
    /// Simulated capture-to-input latency on this tick (`seconds`, e.g. `0.033` for 2 frames at 60 Hz).
    pub capture_to_input_latency_s: f64,
    /// Ground-truth target position at actuation time (`t + capture_to_input_latency_s`).
    pub truth_at_actuation: (f64, f64),
    /// Detector output observed at capture time `t` (may be empty during full drop, low-conf during occlusion, or contain distractors).
    pub detections: Vec<UiDetectionBox>,
}

/// Summary metrics comparing raw-centroid chasing (`conf >= high_conf_threshold`) against
/// `ByteTrackAssociator` + `KalmanCv2D` lead prediction (`PROP-TRACK-01`).
///
/// Availability and accuracy are reported separately:
/// - `*_drop_frames` counts frames on which an estimator had no fresh estimate. That covers a raw
///   miss, or a tracker that is unconfirmed or has expired.
/// - Both RMSEs are computed over the same `paired_frames`: frames on which both estimators had an
///   estimate, either fresh or the last one held.
///
/// Frames before an estimator's first estimate are never scored against a made-up position. A
/// screen-centre placeholder used to be scored there; it hid the lead gain for targets entering
/// at an edge. With `paired_frames == 0`, both RMSEs are `NaN`, meaning there is no evidence,
/// rather than reading as a perfect score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackingReplayReport {
    pub total_frames: usize,
    pub raw_drop_frames: usize,
    pub kalman_drop_frames: usize,
    /// Frames scored in both RMSEs (both estimators had a fresh or held estimate).
    pub paired_frames: usize,
    pub raw_rmse: f64,
    pub kalman_rmse: f64,
}

/// Evaluates raw high-confidence centroid chasing vs ByteTrack + Kalman lead prediction across an
/// offline trajectory with occlusion and latency jitter (`PROP-TRACK-01` evidence gate).
///
/// Each estimator holds its last estimate through drops, which is what an actuator would aim at.
/// Accuracy is scored only on frames where both have one; see `TrackingReplayReport`.
pub fn evaluate_tracking_replay(
    samples: &[TrackingReplaySample],
    target_class_id: usize,
    config: ByteTrackConfig,
) -> TrackingReplayReport {
    let mut tracker = ByteTrackAssociator::new(config);
    let mut raw_drop_frames = 0usize;
    let mut kalman_drop_frames = 0usize;
    let mut paired_frames = 0usize;
    let mut raw_sq_err_sum = 0.0f64;
    let mut kalman_sq_err_sum = 0.0f64;
    let mut last_raw_pos: Option<(f64, f64)> = None;
    let mut last_kalman_pos: Option<(f64, f64)> = None;

    for sample in samples {
        // Raw centroid baseline: picks highest high-confidence detection of target_class_id with zero velocity lead.
        let raw_hit = sample
            .detections
            .iter()
            .filter(|d| {
                d.class_id == target_class_id
                    && d.confidence.is_finite()
                    && d.confidence >= config.high_conf_threshold
            })
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
        if let Some(det) = raw_hit {
            last_raw_pos = Some((det.cx as f64, det.cy as f64));
        } else {
            raw_drop_frames += 1;
        }

        // Kalman + ByteTrack with capture-to-input lead prediction. A Tentative track is not an
        // estimate: it has not met min_hits_to_confirm, so the frame counts as a drop.
        let _ = tracker.update(&sample.detections, sample.dt_s);
        if let Some(track) = tracker.primary_target(Some(target_class_id)) {
            last_kalman_pos = Some(track.lead_position(sample.capture_to_input_latency_s));
        } else {
            kalman_drop_frames += 1;
        }

        let (Some(raw_est), Some(kalman_est)) = (last_raw_pos, last_kalman_pos) else {
            continue;
        };
        let (tx, ty) = sample.truth_at_actuation;
        if !tx.is_finite() || !ty.is_finite() {
            continue;
        }
        paired_frames += 1;
        let rdx = raw_est.0 - tx;
        let rdy = raw_est.1 - ty;
        raw_sq_err_sum += rdx * rdx + rdy * rdy;

        let kdx = kalman_est.0 - tx;
        let kdy = kalman_est.1 - ty;
        kalman_sq_err_sum += kdx * kdx + kdy * kdy;
    }

    let (raw_rmse, kalman_rmse) = if paired_frames == 0 {
        (f64::NAN, f64::NAN)
    } else {
        let n = paired_frames as f64;
        ((raw_sq_err_sum / n).sqrt(), (kalman_sq_err_sum / n).sqrt())
    };
    TrackingReplayReport {
        total_frames: samples.len(),
        raw_drop_frames,
        kalman_drop_frames,
        paired_frames,
        raw_rmse,
        kalman_rmse,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kalman_cv_2d_converges_on_velocity_and_predicts_ahead() {
        let mut kf = KalmanCv2D::new(0.10, 0.20);
        let dt = 1.0 / 60.0;
        let vx_true = 0.60; // +0.60 viewport units/sec
        let vy_true = -0.30;

        for step in 1..=15 {
            let t = (step as f64) * dt;
            kf.predict(dt);
            assert!(kf.update_scaled(0.10 + vx_true * t, 0.20 + vy_true * t, 1.0));
        }

        let (_, _, vx_est, vy_est) = kf.state();
        assert!(
            (vx_est - vx_true).abs() < 0.06,
            "expected vx ~ {vx_true}, got {vx_est}"
        );
        assert!(
            (vy_est - vy_true).abs() < 0.06,
            "expected vy ~ {vy_true}, got {vy_est}"
        );

        // 2-frame lead (33.3 ms) compensates forward displacement.
        let lead = 2.0 * dt;
        let (px, py) = kf.predict_ahead(lead);
        let (cx, cy, _, _) = kf.state();
        assert!((px - (cx + vx_est * lead)).abs() < 1e-9);
        assert!((py - (cy + vy_est * lead)).abs() < 1e-9);
    }

    #[test]
    fn bytetrack_bridges_low_conf_occlusion_and_blocks_low_conf_ghost_spawns() {
        let mut tracker = ByteTrackAssociator::default();
        let dt = 1.0 / 60.0;

        // Low-confidence noise alone must NEVER spawn a track.
        let ghost = UiDetectionBox {
            class_id: 7,
            cx: 0.8,
            cy: 0.8,
            width: 0.08,
            height: 0.08,
            confidence: 0.35,
        };
        assert!(tracker.update(&[ghost], dt).is_empty());

        // Frame 1-2: High-confidence moving target confirms track #1.
        for i in 0..3 {
            let cx = 0.20 + (i as f32) * 0.02;
            let det = UiDetectionBox {
                class_id: 1,
                cx,
                cy: 0.50,
                width: 0.10,
                height: 0.10,
                confidence: 0.90,
            };
            let _ = tracker.update(&[det], dt);
        }
        let confirmed = tracker.primary_target(Some(1)).expect("confirmed track");
        assert_eq!(confirmed.lifecycle, TrackLifecycle::Confirmed);
        let id = confirmed.track_id;

        // Frame 4-5: Partial occlusion drops detector confidence to 0.25 (Stage 2).
        for i in 3..5 {
            let cx = 0.20 + (i as f32) * 0.02;
            let low_det = UiDetectionBox {
                class_id: 1,
                cx,
                cy: 0.50,
                width: 0.10,
                height: 0.10,
                confidence: 0.25,
            };
            let _ = tracker.update(&[low_det], dt);
            let active = tracker
                .primary_target(Some(1))
                .expect("Stage 2 keeps track alive");
            assert_eq!(active.track_id, id);
            assert_eq!(active.lifecycle, TrackLifecycle::Confirmed);
            assert_eq!(active.coast_frames, 0);
        }

        // Frame 6-7: Complete 2-frame dropout coasts smoothly, then expires after > max_coast_frames.
        let _ = tracker.update(&[], dt);
        let coasting = tracker.primary_target(Some(1)).expect("coasting track");
        assert_eq!(coasting.lifecycle, TrackLifecycle::Coasting);
        assert_eq!(coasting.coast_frames, 1);

        for _ in 0..DEFAULT_MAX_COAST_FRAMES {
            let _ = tracker.update(&[], dt);
        }
        assert!(
            tracker.primary_target(Some(1)).is_none(),
            "stale coasting track must expire fail-closed"
        );
    }

    #[test]
    fn offline_occlusion_and_latency_jitter_replay_beats_raw_centroid_chasing() {
        let dt = 1.0 / 60.0;
        let vx = 0.45f64;
        let vy = 0.20f64;
        let mut samples = Vec::new();

        for frame in 0..40usize {
            let t = (frame as f64) * dt;
            // Deterministic 1.5–2.5 frame capture-to-input latency jitter.
            let jitter_frames = 1.5 + ((frame % 3) as f64) * 0.5;
            let latency_s = jitter_frames * dt;
            let cx_capture = 0.12 + vx * t;
            let cy_capture = 0.25 + vy * t;
            let truth_actuation = (0.12 + vx * (t + latency_s), 0.25 + vy * (t + latency_s));

            let detections = if (12..16).contains(&frame) {
                // Partial occlusion window: confidence dips into Stage 2 [0.15, 0.60).
                vec![UiDetectionBox {
                    class_id: 2,
                    cx: cx_capture as f32,
                    cy: cy_capture as f32,
                    width: 0.08,
                    height: 0.08,
                    confidence: 0.28,
                }]
            } else if frame == 24 || frame == 25 {
                // Full 2-frame capture dropout.
                Vec::new()
            } else {
                vec![UiDetectionBox {
                    class_id: 2,
                    cx: cx_capture as f32,
                    cy: cy_capture as f32,
                    width: 0.08,
                    height: 0.08,
                    confidence: 0.91,
                }]
            };

            samples.push(TrackingReplaySample {
                dt_s: dt,
                capture_to_input_latency_s: latency_s,
                truth_at_actuation: truth_actuation,
                detections,
            });
        }

        let report = evaluate_tracking_replay(&samples, 2, ByteTrackConfig::default());
        assert_eq!(report.total_frames, 40);
        // Raw centroid drops all 4 low-conf occlusion frames + 2 full-dropout frames = 6 drops.
        assert_eq!(report.raw_drop_frames, 6);
        // Kalman + ByteTrack only has 1 unconfirmed warm-up frame at t=0; 0 drops during occlusion or 2-frame coast!
        assert!(
            report.kalman_drop_frames <= 1,
            "expected <= 1 warm-up drop, got {}",
            report.kalman_drop_frames
        );
        assert!(
            report.kalman_rmse < report.raw_rmse * 0.55,
            "expected Kalman lead RMSE ({:.5}) to beat raw centroid RMSE ({:.5}) by >45%",
            report.kalman_rmse,
            report.raw_rmse
        );
        assert_eq!(
            report.paired_frames, 39,
            "frame 0 has no confirmed track yet"
        );
    }

    #[test]
    fn replay_scores_edge_entering_targets_without_a_centre_placeholder() {
        // A target entering at the left edge at constant velocity. Frame 0 confirms nothing,
        // so it must be counted as a drop and left out of both RMSEs instead of being scored
        // as a (0.5, 0.5) guess that is 0.5 away from the truth.
        let dt = 1.0 / 15.0;
        let vx = 0.3;
        let samples: Vec<TrackingReplaySample> = (0..30)
            .map(|k| {
                let x = 0.02 + vx * dt * k as f64;
                TrackingReplaySample {
                    dt_s: dt,
                    capture_to_input_latency_s: dt,
                    truth_at_actuation: (x + vx * dt, 0.4),
                    detections: vec![UiDetectionBox {
                        class_id: 0,
                        cx: x as f32,
                        cy: 0.4,
                        width: 0.05,
                        height: 0.05,
                        confidence: 0.9,
                    }],
                }
            })
            .collect();
        let report = evaluate_tracking_replay(&samples, 0, ByteTrackConfig::default());
        assert_eq!(report.kalman_drop_frames, 1);
        assert_eq!(report.paired_frames, 29);
        // Raw chasing lags one frame of motion (0.02); a placeholder frame would add ~0.09 RMSE.
        assert!(
            (report.raw_rmse - vx * dt).abs() < 1e-3,
            "raw {}",
            report.raw_rmse
        );
        assert!(
            report.kalman_rmse < report.raw_rmse * 0.6,
            "kalman {} raw {}",
            report.kalman_rmse,
            report.raw_rmse
        );
    }

    #[test]
    fn replay_without_any_estimate_reports_no_evidence_not_zero_error() {
        let samples = vec![
            TrackingReplaySample {
                dt_s: 0.05,
                capture_to_input_latency_s: 0.05,
                truth_at_actuation: (0.2, 0.2),
                detections: Vec::new(),
            };
            5
        ];
        let report = evaluate_tracking_replay(&samples, 0, ByteTrackConfig::default());
        assert_eq!(report.paired_frames, 0);
        assert_eq!(report.raw_drop_frames, 5);
        assert_eq!(report.kalman_drop_frames, 5);
        assert!(report.raw_rmse.is_nan() && report.kalman_rmse.is_nan());
    }
}
