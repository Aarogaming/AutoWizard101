//! `diego_vision`: Offline, example-based Dueling Diego observer and scene tracker.
//!
//! Pure-Rust port of `tools/diego_vision.py` (template matching via `TM_SQDIFF_NORMED`,
//! cross-label ambiguity rejection, non-maximum suppression, consecutive-frame association,
//! and conservative uncalibrated review suggestions).
//!
//! # Safety & Fail-Closed Boundaries
//! - Offline observation only: contains no screen capture, window hooks, network I/O, or input
//!   dispatch APIs (`input_sent` is always `false`).
//! - Never predicts or schedules enemy spawns (`spawn_sequence_assumed` is always `false`).
//! - Conflicting labels within the ambiguity similarity margin are suppressed instead of picking
//!   an arbitrary winner; non-consecutive frames reset confirmation counts.
//! - Constant/low-detail crops (per-channel RGB stddev `< 8.0`) and out-of-bounds ROIs are
//!   rejected so background patches cannot masquerade as game subjects.

use maelstrom_core::data_service::{CallSpec, Capability, CapabilityProvider, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "reflex.vision.diego-observe",
        inputs: &["rgb-frame", "diego-example-pack", "similarity-threshold"],
        outputs: &["diego-observer-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Supported Dueling Diego subject labels (exact parity with `tools/diego_vision.py::LABELS`).
pub const DIEGO_LABELS: [&str; 13] = [
    "Diego",
    "Barrel",
    "Gobbler",
    "Gobbler shield high",
    "Gobbler shield low",
    "Pirate",
    "Pirate windup",
    "Fire Elf",
    "Nose Goblin",
    "Skeleton",
    "Roberto",
    "Projectile",
    "Falling stalactite",
];

/// Maximum number of reference examples admitted in a single pack (`tools/diego_vision.py`).
pub const MAX_EXAMPLES: usize = 80;
/// Minimum allowed width or height in pixels for an ROI or example crop (`tools/diego_vision.py`).
pub const MIN_CROP_SIDE: u32 = 8;
/// Maximum allowed width or height in pixels for an example crop (`tools/diego_vision.py`).
pub const MAX_CROP_SIDE: u32 = 1024;
/// Minimum peak per-channel RGB population standard deviation for an example crop.
/// Constant/plain patches match backgrounds ambiguously and cannot identify a subject.
pub const MIN_CROP_CHANNEL_STDDEV: f64 = 8.0;
/// Default normalized template similarity threshold (`1.0 - TM_SQDIFF_NORMED`).
pub const DEFAULT_SIMILARITY_THRESHOLD: f64 = 0.94;
/// Minimum accepted similarity threshold.
pub const MIN_SIMILARITY_THRESHOLD: f64 = 0.8;
/// Maximum accepted similarity threshold.
pub const MAX_SIMILARITY_THRESHOLD: f64 = 0.999;
/// Maximum number of local peaks extracted per reference example before NMS (`tools/diego_vision.py`).
pub const MAX_PEAKS_PER_TEMPLATE: usize = 12;
/// Cross-label similarity margin within which overlapping competing labels are suppressed as ambiguous.
pub const AMBIGUITY_SIMILARITY_MARGIN: f64 = 0.025;
/// Intersection-over-minimum-area overlap threshold used for ambiguity rejection and NMS.
pub const NMS_OVERLAP_THRESHOLD: f64 = 0.35;
/// Horizontal pixel delta deadband for classifying relative motion as approaching vs receding.
pub const MOTION_DELTA_PX: f64 = 3.0;
/// Standard limitation disclaimer emitted in every observer report.
pub const OBSERVER_LIMITATIONS: &str =
    "Example similarity is not probability. No motion or input timing is inferred from one frame.";

/// Tightly packed 24-bit RGB image buffer (`width * height * 3` bytes, row-major).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbImage {
    /// Image width in pixels (`>= 1`).
    pub width: u32,
    /// Image height in pixels (`>= 1`).
    pub height: u32,
    /// Packed `R, G, B` pixel bytes in row-major order.
    pub rgb: Vec<u8>,
}

impl RgbImage {
    /// Constructs a validated RGB image buffer, failing closed on zero dimensions or length mismatch.
    pub fn new(width: u32, height: u32, rgb: Vec<u8>) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err(String::from("Invalid example image size."));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(3))
            .ok_or_else(|| String::from("Image dimensions overflow byte capacity."))?;
        if rgb.len() != expected {
            return Err(format!(
                "RGB byte length {} does not match {}x{}x3 ({expected}).",
                rgb.len(),
                width,
                height
            ));
        }
        Ok(Self { width, height, rgb })
    }

    /// Returns `(width, height)`.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Extracts an owned sub-image inside `rect` after verifying bounds.
    pub fn crop(&self, rect: DiegoRect) -> Result<Self, String> {
        let checked = validate_rect(rect, self.size())?;
        let w = checked.width as usize;
        let h = checked.height as usize;
        let stride = (self.width as usize).saturating_mul(3);
        let row_bytes = w.saturating_mul(3);
        let mut out = Vec::with_capacity(h.saturating_mul(row_bytes));
        for row in 0..h {
            let src_y = (checked.y as usize).saturating_add(row);
            let start = src_y
                .saturating_mul(stride)
                .saturating_add((checked.x as usize).saturating_mul(3));
            let end = start.saturating_add(row_bytes);
            let slice = self
                .rgb
                .get(start..end)
                .ok_or_else(|| String::from("Crop coordinates exceed image buffer."))?;
            out.extend_from_slice(slice);
        }
        Self::new(checked.width, checked.height, out)
    }
}

/// Axis-aligned pixel rectangle `[x, y, width, height]` in source image coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiegoRect {
    /// Left edge in pixels.
    pub x: u32,
    /// Top edge in pixels.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl DiegoRect {
    /// Constructs a rectangle from `(x, y, width, height)`.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `[x, y, width, height]`.
    pub const fn to_array(self) -> [u32; 4] {
        [self.x, self.y, self.width, self.height]
    }

    /// Returns the floating-point center `(x + width / 2.0, y + height / 2.0)`.
    pub fn center(self) -> (f64, f64) {
        (
            f64::from(self.x) + f64::from(self.width) / 2.0,
            f64::from(self.y) + f64::from(self.height) / 2.0,
        )
    }
}

/// Validates that `rect` is at least `8x8` pixels and lies entirely within `size`.
pub fn validate_rect(rect: DiegoRect, size: (u32, u32)) -> Result<DiegoRect, String> {
    let right = rect.x.checked_add(rect.width);
    let bottom = rect.y.checked_add(rect.height);
    if rect.width < MIN_CROP_SIDE
        || rect.height < MIN_CROP_SIDE
        || right.is_none_or(|r| r > size.0)
        || bottom.is_none_or(|b| b > size.1)
    {
        return Err(String::from(
            "Select an area at least 8 by 8 pixels inside the image.",
        ));
    }
    Ok(rect)
}

/// Validates that `label` is one of [`DIEGO_LABELS`].
pub fn is_valid_diego_label(label: &str) -> bool {
    DIEGO_LABELS.contains(&label)
}

/// Validates that `name` is a safe single-segment `.png` filename with no traversal characters.
pub fn is_safe_example_filename(name: &str) -> bool {
    !name.is_empty()
        && name.ends_with(".png")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name != "."
        && name != ".."
        && !name.contains("..")
}

/// Validates example crop dimensions (`8..=1024`) and rejects constant/plain patches whose maximum
/// per-channel RGB standard deviation is below [`MIN_CROP_CHANNEL_STDDEV`].
pub fn validate_example_crop(crop: &RgbImage) -> Result<(), String> {
    let min_side = crop.width.min(crop.height);
    let max_side = crop.width.max(crop.height);
    if min_side < MIN_CROP_SIDE || max_side > MAX_CROP_SIDE {
        return Err(String::from(
            "Examples must be between 8 and 1024 pixels on each side.",
        ));
    }
    let pixel_count = (crop.width as usize).saturating_mul(crop.height as usize);
    if pixel_count == 0 {
        return Err(String::from(
            "Examples must be between 8 and 1024 pixels on each side.",
        ));
    }
    let n = pixel_count as f64;
    let mut sum = [0.0f64; 3];
    for px in crop.rgb.chunks_exact(3) {
        sum[0] += f64::from(px[0]);
        sum[1] += f64::from(px[1]);
        sum[2] += f64::from(px[2]);
    }
    let mean = [sum[0] / n, sum[1] / n, sum[2] / n];
    let mut sq = [0.0f64; 3];
    for px in crop.rgb.chunks_exact(3) {
        let dr = f64::from(px[0]) - mean[0];
        let dg = f64::from(px[1]) - mean[1];
        let db = f64::from(px[2]) - mean[2];
        sq[0] += dr * dr;
        sq[1] += dg * dg;
        sq[2] += db * db;
    }
    let max_std = (sq[0] / n)
        .sqrt()
        .max((sq[1] / n).sqrt())
        .max((sq[2] / n).sqrt());
    if !max_std.is_finite() || max_std < MIN_CROP_CHANNEL_STDDEV {
        return Err(String::from(
            "That example is too plain. Select a recognizable subject with detail.",
        ));
    }
    Ok(())
}

/// Computes intersection area divided by the smaller box area (`tools/diego_vision.py::overlap`).
pub fn overlap_ratio(first: DiegoRect, second: DiegoRect) -> f64 {
    let a_right = u64::from(first.x).saturating_add(u64::from(first.width));
    let a_bottom = u64::from(first.y).saturating_add(u64::from(first.height));
    let b_right = u64::from(second.x).saturating_add(u64::from(second.width));
    let b_bottom = u64::from(second.y).saturating_add(u64::from(second.height));

    let inter_w = a_right
        .min(b_right)
        .saturating_sub(u64::from(first.x).max(u64::from(second.x)));
    let inter_h = a_bottom
        .min(b_bottom)
        .saturating_sub(u64::from(first.y).max(u64::from(second.y)));
    let area = inter_w.saturating_mul(inter_h);
    let min_area = u64::from(first.width)
        .saturating_mul(u64::from(first.height))
        .min(u64::from(second.width).saturating_mul(u64::from(second.height)));
    if min_area == 0 {
        return 0.0;
    }
    (area as f64) / (min_area as f64)
}

/// One detected subject match produced by [`DiegoExamplePack::detect`].
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    /// Subject label from [`DIEGO_LABELS`].
    pub label: String,
    /// Bounding box in full-frame source coordinates.
    pub rect: DiegoRect,
    /// Normalized template similarity (`1.0 - TM_SQDIFF_NORMED`), rounded to 4 decimal places.
    pub similarity: f64,
}

impl Detection {
    /// Returns the floating-point center of the detection box.
    pub fn center(&self) -> (f64, f64) {
        self.rect.center()
    }
}

/// One labeled reference crop stored inside a [`DiegoExamplePack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiegoExample {
    /// Subject label from [`DIEGO_LABELS`].
    pub label: String,
    /// Safe local `.png` filename inside the pack directory.
    pub file: String,
    /// Validated RGB crop pixels.
    pub image: RgbImage,
}

/// Local example-based template pack tied to one exact source frame size and play-area ROI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiegoExamplePack {
    /// Exact source frame `(width, height)` this pack was authored for.
    pub size: (u32, u32),
    /// User-selected play-area ROI inside `size`.
    pub roi: DiegoRect,
    /// Validated labeled reference examples (`<= MAX_EXAMPLES`).
    pub examples: Vec<DiegoExample>,
}

impl DiegoExamplePack {
    /// Creates an empty example pack configured for `size` and `roi`.
    pub fn new(size: (u32, u32), roi: DiegoRect) -> Result<Self, String> {
        if size.0 == 0 || size.1 == 0 {
            return Err(String::from("Invalid example image size."));
        }
        let checked = validate_rect(roi, size)?;
        Ok(Self {
            size,
            roi: checked,
            examples: Vec::new(),
        })
    }

    /// Reconfigures `size` and `roi` when the pack has no examples; refuses once examples exist.
    pub fn configure(&mut self, size: (u32, u32), roi: DiegoRect) -> Result<(), String> {
        if size.0 == 0 || size.1 == 0 {
            return Err(String::from("Invalid example image size."));
        }
        let checked = validate_rect(roi, size)?;
        if !self.examples.is_empty() && (size != self.size || checked != self.roi) {
            return Err(String::from(
                "Start a new example pack to change the play area or source size.",
            ));
        }
        self.size = size;
        self.roi = checked;
        Ok(())
    }

    /// Appends a pre-cropped example after validating label, filename, count cap, and detail.
    pub fn add_crop(
        &mut self,
        label: impl Into<String>,
        file: impl Into<String>,
        crop: RgbImage,
    ) -> Result<(), String> {
        let label = label.into();
        let file = file.into();
        if !is_valid_diego_label(&label) {
            return Err(String::from("Unrecognized example label."));
        }
        if !is_safe_example_filename(&file) {
            return Err(String::from(
                "Example files must be PNGs inside the pack folder.",
            ));
        }
        if self.examples.len() >= MAX_EXAMPLES {
            return Err(String::from(
                "This pack already contains 80 examples. Start a new pack.",
            ));
        }
        validate_example_crop(&crop)?;
        self.examples.push(DiegoExample {
            label,
            file,
            image: crop,
        });
        Ok(())
    }

    /// Crops `rect` from a full source `image` inside the configured `roi` and appends it.
    pub fn add_from_image(
        &mut self,
        image: &RgbImage,
        rect: DiegoRect,
        label: impl Into<String>,
        file: impl Into<String>,
    ) -> Result<(), String> {
        if image.size() != self.size {
            return Err(String::from(
                "Mark the play area for this image size first.",
            ));
        }
        let label = label.into();
        if !is_valid_diego_label(&label) {
            return Err(String::from("Choose a supported label."));
        }
        let checked = validate_rect(rect, image.size())?;
        let roi_right = self.roi.x.saturating_add(self.roi.width);
        let roi_bottom = self.roi.y.saturating_add(self.roi.height);
        let box_right = checked.x.saturating_add(checked.width);
        let box_bottom = checked.y.saturating_add(checked.height);
        if checked.x < self.roi.x
            || checked.y < self.roi.y
            || box_right > roi_right
            || box_bottom > roi_bottom
        {
            return Err(String::from(
                "Select the subject entirely inside the marked play area.",
            ));
        }
        let crop = image.crop(checked)?;
        self.add_crop(label, file, crop)
    }

    /// Matches every example template inside `self.roi` using normalized squared difference
    /// (`1.0 - TM_SQDIFF_NORMED`), applies peak suppression, drops cross-label ambiguous overlaps,
    /// and applies non-maximum suppression.
    pub fn detect(&self, image: &RgbImage, threshold: f64) -> Result<Vec<Detection>, String> {
        if !threshold.is_finite()
            || !(MIN_SIMILARITY_THRESHOLD..=MAX_SIMILARITY_THRESHOLD).contains(&threshold)
        {
            return Err(String::from(
                "Similarity threshold must be between 0.8 and 0.999.",
            ));
        }
        if image.size() != self.size {
            return Err(String::from(
                "Image size differs from this pack. Use matching captures or a new pack.",
            ));
        }

        let roi_frame = image.crop(self.roi)?;
        let fw = roi_frame.width as usize;
        let fh = roi_frame.height as usize;
        let ii_sq = build_rgb_sq_integral(&roi_frame);
        let ii_stride = fw.saturating_add(1);
        let max_norm_err = 1.0 - threshold;

        let mut candidates = Vec::new();
        for example in &self.examples {
            let tw = example.image.width as usize;
            let th = example.image.height as usize;
            if tw > fw || th > fh {
                continue;
            }
            let tpl_sq_sum = rgb_sq_sum(&example.image.rgb);
            if tpl_sq_sum == 0 {
                continue;
            }
            let out_w = fw.saturating_sub(tw).saturating_add(1);
            let out_h = fh.saturating_sub(th).saturating_add(1);
            let mut scores = vec![2.0f64; out_w.saturating_mul(out_h)];

            let frame_row_stride = fw.saturating_mul(3);
            let tpl_row_stride = tw.saturating_mul(3);

            for py in 0..out_h {
                for px in 0..out_w {
                    let img_sq_sum = rect_integral_sum(&ii_sq, ii_stride, px, py, tw, th);
                    if img_sq_sum == 0 {
                        continue;
                    }
                    let denom = ((tpl_sq_sum as f64) * (img_sq_sum as f64)).sqrt();
                    if !denom.is_finite() || denom <= 0.0 {
                        continue;
                    }
                    // Exact upper bound on raw sqdiff for similarity >= threshold (with +2 integer
                    // margin so floating-point rounding near the threshold never causes a false miss).
                    let sqdiff_cap = ((max_norm_err * denom).ceil() as u64).saturating_add(2);
                    let mut sqdiff: u64 = 0;
                    let mut exceeded = false;
                    for ty in 0..th {
                        let f_off = py
                            .saturating_add(ty)
                            .saturating_mul(frame_row_stride)
                            .saturating_add(px.saturating_mul(3));
                        let t_off = ty.saturating_mul(tpl_row_stride);
                        let f_row = &roi_frame.rgb[f_off..f_off + tpl_row_stride];
                        let t_row = &example.image.rgb[t_off..t_off + tpl_row_stride];
                        for (&fv, &tv) in f_row.iter().zip(t_row.iter()) {
                            let d = i32::from(fv) - i32::from(tv);
                            sqdiff = sqdiff.saturating_add((d * d) as u64);
                        }
                        if sqdiff > sqdiff_cap {
                            exceeded = true;
                            break;
                        }
                    }
                    if !exceeded {
                        let norm = (sqdiff as f64) / denom;
                        if norm.is_finite() {
                            scores[py.saturating_mul(out_w).saturating_add(px)] = norm;
                        }
                    }
                }
            }

            // Cap repeated matches and suppress nearby peaks before combining examples.
            let half_h = th / 2;
            let half_w = tw / 2;
            for _ in 0..MAX_PEAKS_PER_TEMPLATE {
                let mut best_val = f64::INFINITY;
                let mut best_pos: Option<(usize, usize)> = None;
                for py in 0..out_h {
                    let row_start = py.saturating_mul(out_w);
                    for px in 0..out_w {
                        let v = scores[row_start.saturating_add(px)];
                        if v < best_val {
                            best_val = v;
                            best_pos = Some((px, py));
                        }
                    }
                }
                let Some((px, py)) = best_pos else {
                    break;
                };
                let similarity = 1.0 - best_val;
                if !similarity.is_finite() || similarity < threshold {
                    break;
                }
                candidates.push(Detection {
                    label: example.label.clone(),
                    rect: DiegoRect::new(
                        self.roi.x.saturating_add(px as u32),
                        self.roi.y.saturating_add(py as u32),
                        example.image.width,
                        example.image.height,
                    ),
                    similarity: round4(similarity),
                });
                let y0 = py.saturating_sub(half_h);
                let y1 = py.saturating_add(half_h).min(out_h.saturating_sub(1));
                let x0 = px.saturating_sub(half_w);
                let x1 = px.saturating_add(half_w).min(out_w.saturating_sub(1));
                for sy in y0..=y1 {
                    let row_start = sy.saturating_mul(out_w);
                    for sx in x0..=x1 {
                        scores[row_start.saturating_add(sx)] = 2.0;
                    }
                }
            }
        }

        candidates.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));

        let mut kept: Vec<Detection> = Vec::new();
        for candidate in &candidates {
            let ambiguous = candidates.iter().any(|other| {
                other.label != candidate.label
                    && (other.similarity - candidate.similarity).abs() < AMBIGUITY_SIMILARITY_MARGIN
                    && overlap_ratio(candidate.rect, other.rect) > NMS_OVERLAP_THRESHOLD
            });
            if ambiguous {
                continue;
            }
            if !kept
                .iter()
                .any(|other| overlap_ratio(candidate.rect, other.rect) > NMS_OVERLAP_THRESHOLD)
            {
                kept.push(candidate.clone());
            }
        }

        Ok(kept)
    }
}

/// Relative horizontal motion of a tracked subject with respect to a uniquely located Diego.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionTrend {
    /// Gap to Diego shrank by more than [`MOTION_DELTA_PX`] pixels since the previous frame.
    Approaching,
    /// Gap to Diego grew by more than [`MOTION_DELTA_PX`] pixels since the previous frame.
    Receding,
    /// Gap to Diego stayed within `±MOTION_DELTA_PX` pixels.
    Steady,
    /// Insufficient consecutive frames or Diego could not be uniquely localized.
    Unknown,
}

impl MotionTrend {
    /// Lowercase wire string matching `tools/diego_vision.py`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approaching => "approaching",
            Self::Receding => "receding",
            Self::Steady => "steady",
            Self::Unknown => "unknown",
        }
    }
}

/// One currently visible tracked subject maintained by [`DiegoSceneTracker`].
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedSubject {
    /// Latest detection associated with this subject.
    pub detection: Detection,
    /// Number of consecutive frames in which this subject was associated (`>= 1`).
    pub consecutive_frames: u64,
    /// Signed horizontal center offset `subject_x - diego_x`, if exactly one Diego is visible.
    pub gap: Option<f64>,
    /// Classified relative motion trend.
    pub relative_motion: MotionTrend,
}

/// Associates only currently visible subjects across strictly consecutive frames (`frame_id + 1`).
///
/// Absent subjects are discarded immediately; no spawn order or off-screen memory is assumed.
#[derive(Debug, Clone, Default)]
pub struct DiegoSceneTracker {
    previous: Vec<TrackedSubject>,
    frame_id: Option<i64>,
    current: Vec<TrackedSubject>,
}

impl DiegoSceneTracker {
    /// Creates an empty tracker with no prior frame history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates tracked subjects for `frame_id` and returns the active track list.
    ///
    /// Re-inspecting the same `frame_id` returns the existing tracks without advancing confirmation
    /// counts; skipped or backwards frame IDs reset prior association state.
    pub fn update(&mut self, detections: &[Detection], frame_id: i64) -> &[TrackedSubject] {
        if self.frame_id == Some(frame_id) {
            return &self.current;
        }
        if let Some(prev_id) = self.frame_id {
            if frame_id != prev_id.saturating_add(1) {
                self.previous.clear();
            }
        }

        let mut used = vec![false; self.previous.len()];
        let players: Vec<&Detection> = detections.iter().filter(|d| d.label == "Diego").collect();
        let player_x = if players.len() == 1 {
            Some(players[0].center().0)
        } else {
            None
        };

        let mut current = Vec::with_capacity(detections.len());
        for item in detections {
            let (ix, iy) = item.center();
            let max_dx = 100.0_f64.max(f64::from(item.rect.width) * 2.0);
            let max_dy = 70.0_f64.max(f64::from(item.rect.height));

            let mut best_idx: Option<usize> = None;
            let mut best_dist_sq = f64::INFINITY;
            for (idx, old) in self.previous.iter().enumerate() {
                if used[idx] || old.detection.label != item.label {
                    continue;
                }
                let (ox, oy) = old.detection.center();
                let dx = ox - ix;
                let dy = oy - iy;
                if dx.abs() < max_dx && dy.abs() < max_dy {
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq < best_dist_sq {
                        best_dist_sq = dist_sq;
                        best_idx = Some(idx);
                    }
                }
            }

            let matched = best_idx.map(|idx| {
                used[idx] = true;
                &self.previous[idx]
            });
            let gap = player_x.map(|px| ix - px);
            let trend = match (matched, gap) {
                (Some(old), Some(cur_gap)) => match old.gap {
                    Some(old_gap) => {
                        let change = cur_gap - old_gap;
                        if change < -MOTION_DELTA_PX {
                            MotionTrend::Approaching
                        } else if change > MOTION_DELTA_PX {
                            MotionTrend::Receding
                        } else {
                            MotionTrend::Steady
                        }
                    }
                    None => MotionTrend::Unknown,
                },
                _ => MotionTrend::Unknown,
            };

            current.push(TrackedSubject {
                detection: item.clone(),
                consecutive_frames: matched
                    .map_or(1, |old| old.consecutive_frames.saturating_add(1)),
                gap,
                relative_motion: trend,
            });
        }

        // Absent subjects are discarded immediately; there is no remembered next enemy.
        self.frame_id = Some(frame_id);
        self.previous = current.clone();
        self.current = current;
        &self.current
    }
}

/// Generates conservative human-review prompts from current detections and optional tracks.
///
/// Never emits executable actions or calibrated timings (exact parity with
/// `tools/diego_vision.py::suggestions`).
pub fn build_suggestions(
    detections: &[Detection],
    tracks: Option<&[TrackedSubject]>,
) -> Vec<String> {
    let players: Vec<&Detection> = detections.iter().filter(|d| d.label == "Diego").collect();
    if players.len() != 1 {
        return vec![String::from(
            "Unknown: identify exactly one Diego before suggesting responses.",
        )];
    }
    let player = players[0];
    if let Some(tr) = tracks {
        let player_confirmed = tr
            .iter()
            .any(|track| track.detection == *player && track.consecutive_frames >= 2);
        if !player_confirmed {
            return vec![String::from(
                "Acquire Diego in a second consecutive frame before suggesting responses.",
            )];
        }
    }

    let mut threats: Vec<&Detection> = detections.iter().filter(|d| d.label != "Diego").collect();
    if threats.is_empty() {
        return vec![String::from(
            "No known threat detected. Unrecognized objects may still be present.",
        )];
    }

    let player_cx = player.center().0;
    threats.sort_by(|a, b| {
        let da = (a.center().0 - player_cx).abs();
        let db = (b.center().0 - player_cx).abs();
        da.total_cmp(&db)
    });

    let mut prompts = Vec::new();
    for threat in threats {
        if threat.center().0 < player_cx {
            continue;
        }
        let gap = threat
            .rect
            .x
            .saturating_sub(player.rect.x.saturating_add(player.rect.width));
        let track = tracks.and_then(|tr| tr.iter().find(|t| t.detection == *threat));
        if tracks.is_some() && track.is_none_or(|t| t.consecutive_frames < 2) {
            prompts.push(format!(
                "{}: new match; verify in the next frame before choosing a response.",
                threat.label
            ));
            continue;
        }
        let trend = track.map_or(MotionTrend::Unknown, |t| t.relative_motion);
        let response = match threat.label.as_str() {
            "Barrel" => "Jump candidate; check approach distance.",
            "Projectile" => "Dodge candidate; verify its height and direction.",
            "Falling stalactite" => "Check vertical danger; do not move underneath it.",
            "Gobbler shield high" => "Low attack candidate; confirm shield pose.",
            "Gobbler shield low" => "High attack candidate; confirm shield pose.",
            "Pirate windup" => "Attack opportunity candidate; confirm range.",
            "Roberto" => "Track falling stalactites and boss position.",
            _ => "Inspect attack height and pose before choosing a response.",
        };
        prompts.push(format!(
            "{}: gap {}px, relative motion {}. {} Timing is uncalibrated.",
            threat.label,
            gap,
            trend.as_str(),
            response
        ));
    }

    if prompts.is_empty() {
        vec![String::from(
            "Known objects are behind Diego; inspect the next frame.",
        )]
    } else {
        prompts.truncate(4);
        prompts
    }
}

/// Complete offline observer report for one frame (`tools/diego_vision.py::report` parity).
#[derive(Debug, Clone, PartialEq)]
pub struct DiegoObserverReport {
    /// Fixed mode tag (`"offline-observer"`).
    pub mode: &'static str,
    /// Always `false`; this module never dispatches input.
    pub input_sent: bool,
    /// Source image dimensions `[width, height]`.
    pub source_size: [u32; 2],
    /// Configured play-area ROI `[x, y, width, height]`.
    pub play_area: [u32; 4],
    /// Number of reference examples evaluated.
    pub example_count: usize,
    /// Similarity threshold used for matching.
    pub similarity_threshold: f64,
    /// Retained non-ambiguous detections.
    pub detections: Vec<Detection>,
    /// Active tracked subjects (empty when no tracker was supplied).
    pub tracks: Vec<TrackedSubject>,
    /// Conservative review suggestions.
    pub suggestions: Vec<String>,
    /// Always `false`; spawn ordering is never assumed.
    pub spawn_sequence_assumed: bool,
    /// Standard limitation note.
    pub limitations: &'static str,
}

/// Runs detection, optional tracking, and conservative suggestion synthesis for one frame.
pub fn build_observer_report(
    image: &RgbImage,
    pack: &DiegoExamplePack,
    threshold: f64,
    tracker: Option<&mut DiegoSceneTracker>,
    frame_id: i64,
) -> Result<DiegoObserverReport, String> {
    let detections = pack.detect(image, threshold)?;
    let (tracks, has_tracker) = match tracker {
        Some(tr) => (tr.update(&detections, frame_id).to_vec(), true),
        None => (Vec::new(), false),
    };
    let suggestions = build_suggestions(&detections, has_tracker.then_some(tracks.as_slice()));
    Ok(DiegoObserverReport {
        mode: "offline-observer",
        input_sent: false,
        source_size: [image.width, image.height],
        play_area: pack.roi.to_array(),
        example_count: pack.examples.len(),
        similarity_threshold: threshold,
        detections,
        tracks,
        suggestions,
        spawn_sequence_assumed: false,
        limitations: OBSERVER_LIMITATIONS,
    })
}

/// Request payload for the [`ObserveDiegoFrame`] data-service capability.
pub struct DiegoObserveRequest<'a> {
    /// Frame to observe.
    pub image: &'a RgbImage,
    /// Configured example pack.
    pub pack: &'a DiegoExamplePack,
    /// Similarity threshold in `0.8..=0.999`.
    pub threshold: f64,
    /// Optional scene tracker updated in-place across consecutive frames.
    pub tracker: Option<&'a mut DiegoSceneTracker>,
    /// Monotonic frame index supplied to `tracker`.
    pub frame_id: i64,
}

/// Data-service capability contract for `reflex.vision.diego-observe`.
pub struct ObserveDiegoFrame;

impl Capability for ObserveDiegoFrame {
    const ID: &'static str = "reflex.vision.diego-observe";
    type Request<'a> = DiegoObserveRequest<'a>;
    type Response = Result<DiegoObserverReport, String>;
}

/// Data-service capability provider for [`ObserveDiegoFrame`].
pub struct DiegoObserver;

impl CapabilityProvider<ObserveDiegoFrame> for DiegoObserver {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, req: DiegoObserveRequest<'_>) -> Result<DiegoObserverReport, String> {
        build_observer_report(
            req.image,
            req.pack,
            req.threshold,
            req.tracker,
            req.frame_id,
        )
    }
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn rgb_sq_sum(rgb: &[u8]) -> u64 {
    rgb.iter().fold(0u64, |acc, &b| {
        acc.saturating_add(u64::from(b) * u64::from(b))
    })
}

fn build_rgb_sq_integral(image: &RgbImage) -> Vec<u64> {
    let w = image.width as usize;
    let h = image.height as usize;
    let stride = w.saturating_add(1);
    let mut ii = vec![0u64; h.saturating_add(1).saturating_mul(stride)];
    for y in 0..h {
        let mut row_acc: u64 = 0;
        let px_row_start = y.saturating_mul(w).saturating_mul(3);
        let cur_row = y.saturating_add(1).saturating_mul(stride);
        let prev_row = y.saturating_mul(stride);
        for x in 0..w {
            let p = px_row_start.saturating_add(x.saturating_mul(3));
            let r = u64::from(image.rgb[p]);
            let g = u64::from(image.rgb[p + 1]);
            let b = u64::from(image.rgb[p + 2]);
            row_acc = row_acc.saturating_add(r * r + g * g + b * b);
            ii[cur_row + x + 1] = ii[prev_row + x + 1].saturating_add(row_acc);
        }
    }
    ii
}

fn rect_integral_sum(ii: &[u64], stride: usize, x: usize, y: usize, w: usize, h: usize) -> u64 {
    let x1 = x.saturating_add(w);
    let y1 = y.saturating_add(h);
    let br = ii[y1.saturating_mul(stride).saturating_add(x1)];
    let tl = ii[y.saturating_mul(stride).saturating_add(x)];
    let bl = ii[y1.saturating_mul(stride).saturating_add(x)];
    let tr = ii[y.saturating_mul(stride).saturating_add(x1)];
    br.saturating_add(tl).saturating_sub(bl).saturating_sub(tr)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic PRNG matching a simple synthetic patch generator for pure-kernel tests.
    fn make_textured_patch(width: u32, height: u32, seed: u64) -> RgbImage {
        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
        for _ in 0..(width as usize * height as usize * 3) {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let byte = 30u8 + (((state >> 33) as u8) % 210);
            rgb.push(byte);
        }
        RgbImage::new(width, height, rgb).expect("patch")
    }

    fn make_canvas(width: u32, height: u32, bg: [u8; 3]) -> RgbImage {
        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
        for _ in 0..(width as usize * height as usize) {
            rgb.extend_from_slice(&bg);
        }
        RgbImage::new(width, height, rgb).expect("canvas")
    }

    fn blit(dst: &mut RgbImage, src: &RgbImage, x: u32, y: u32) {
        for sy in 0..src.height {
            let src_start = (sy as usize) * (src.width as usize) * 3;
            let dst_start = ((y + sy) as usize * dst.width as usize + x as usize) * 3;
            let row_len = (src.width as usize) * 3;
            dst.rgb[dst_start..dst_start + row_len]
                .copy_from_slice(&src.rgb[src_start..src_start + row_len]);
        }
    }

    fn synthetic_demo() -> (DiegoExamplePack, Vec<RgbImage>) {
        let bg = [30, 43, 61];
        let player = make_textured_patch(55, 76, 101);
        let barrel = make_textured_patch(45, 45, 202);

        let mut f0 = make_canvas(760, 420, bg);
        blit(&mut f0, &player, 120, 230);
        blit(&mut f0, &barrel, 550, 261);

        let mut pack =
            DiegoExamplePack::new((760, 420), DiegoRect::new(20, 60, 720, 300)).expect("pack");
        pack.add_from_image(&f0, DiegoRect::new(120, 230, 55, 76), "Diego", "diego.png")
            .expect("diego");
        pack.add_from_image(
            &f0,
            DiegoRect::new(550, 261, 45, 45),
            "Barrel",
            "barrel.png",
        )
        .expect("barrel");

        let mut f1 = make_canvas(760, 420, bg);
        blit(&mut f1, &player, 120, 230);
        blit(&mut f1, &barrel, 330, 261);

        let mut f2 = make_canvas(760, 420, bg);
        blit(&mut f2, &player, 120, 230);
        blit(&mut f2, &barrel, 300, 261);

        (pack, vec![f0, f1, f2])
    }

    #[test]
    fn detects_new_positions_tracks_approach_and_suppresses_plain_frames() {
        let (pack, frames) = synthetic_demo();
        let mut tracker = DiegoSceneTracker::new();

        let r0 = build_observer_report(
            &frames[0],
            &pack,
            DEFAULT_SIMILARITY_THRESHOLD,
            Some(&mut tracker),
            0,
        )
        .expect("r0");
        assert!(!r0.input_sent);
        assert!(!r0.spawn_sequence_assumed);
        assert_eq!(r0.detections.len(), 2);
        assert!(r0.suggestions[0].contains("second consecutive"));

        // Re-inspecting frame 0 must not increment consecutiveFrames.
        let repeat = build_observer_report(
            &frames[0],
            &pack,
            DEFAULT_SIMILARITY_THRESHOLD,
            Some(&mut tracker),
            0,
        )
        .expect("repeat");
        assert_eq!(repeat.tracks[0].consecutive_frames, 1);

        // Barrel jumped 220px (> max(100, 90)), so it is reacquired at 1 frame while Diego reaches 2.
        let r1 = build_observer_report(
            &frames[1],
            &pack,
            DEFAULT_SIMILARITY_THRESHOLD,
            Some(&mut tracker),
            1,
        )
        .expect("r1");
        assert!(r1.suggestions[0].contains("new match"));

        // Barrel moves from x=330 to x=300 -> gap 125px, approaching.
        let r2 = build_observer_report(
            &frames[2],
            &pack,
            DEFAULT_SIMILARITY_THRESHOLD,
            Some(&mut tracker),
            2,
        )
        .expect("r2");
        assert_eq!(
            r2.suggestions[0],
            "Barrel: gap 125px, relative motion approaching. Jump candidate; check approach distance. Timing is uncalibrated."
        );

        // Pure black and random unseen images must produce zero detections.
        let black = make_canvas(760, 420, [0, 0, 0]);
        let r_black = build_observer_report(&black, &pack, DEFAULT_SIMILARITY_THRESHOLD, None, 0)
            .expect("black");
        assert!(r_black.detections.is_empty());
        assert!(r_black.suggestions[0].contains("Unknown"));

        let noise = make_textured_patch(760, 420, 77);
        let r_noise = build_observer_report(&noise, &pack, DEFAULT_SIMILARITY_THRESHOLD, None, 0)
            .expect("noise");
        assert!(r_noise.detections.is_empty());
    }

    #[test]
    fn rejects_invalid_inputs_and_suppresses_conflicting_labels() {
        let (mut pack, frames) = synthetic_demo();

        // Wrong frame size, outside ROI, plain background patch, bad label, reconfigure after add.
        let small = make_canvas(380, 210, [0, 0, 0]);
        assert!(pack.detect(&small, DEFAULT_SIMILARITY_THRESHOLD).is_err());
        assert!(pack
            .add_from_image(&frames[0], DiegoRect::new(1, 1, 20, 20), "Barrel", "b.png")
            .is_err());
        assert!(pack
            .add_from_image(
                &frames[0],
                DiegoRect::new(25, 65, 20, 20),
                "Barrel",
                "b.png"
            )
            .is_err());
        assert!(pack
            .add_from_image(
                &frames[0],
                DiegoRect::new(120, 230, 55, 76),
                "made up",
                "b.png"
            )
            .is_err());
        assert!(pack
            .configure((760, 420), DiegoRect::new(10, 10, 700, 300))
            .is_err());
        assert!(!is_safe_example_filename("../outside.png"));

        // Registering the same barrel crop under a conflicting label suppresses BOTH labels.
        pack.add_from_image(
            &frames[0],
            DiegoRect::new(550, 261, 45, 45),
            "Projectile",
            "proj.png",
        )
        .expect("conflict");
        let detections = pack
            .detect(&frames[0], DEFAULT_SIMILARITY_THRESHOLD)
            .expect("detect");
        assert!(detections.iter().all(|d| d.label != "Barrel"));
        assert!(detections.iter().all(|d| d.label != "Projectile"));
        assert!(detections.iter().any(|d| d.label == "Diego"));
    }

    #[test]
    fn tracker_resets_on_skipped_or_backwards_frames_and_rejects_ambiguous_player() {
        let mut tracker = DiegoSceneTracker::new();
        let diego = Detection {
            label: String::from("Diego"),
            rect: DiegoRect::new(100, 200, 50, 70),
            similarity: 1.0,
        };
        tracker.update(std::slice::from_ref(&diego), 0);
        assert_eq!(
            tracker.update(std::slice::from_ref(&diego), 1)[0].consecutive_frames,
            2
        );
        assert_eq!(
            tracker.update(std::slice::from_ref(&diego), 4)[0].consecutive_frames,
            1
        );
        assert_eq!(
            tracker.update(std::slice::from_ref(&diego), 3)[0].consecutive_frames,
            1
        );

        let ambiguous = vec![
            diego.clone(),
            Detection {
                label: String::from("Diego"),
                rect: DiegoRect::new(200, 200, 50, 70),
                similarity: 1.0,
            },
            Detection {
                label: String::from("Barrel"),
                rect: DiegoRect::new(300, 220, 40, 40),
                similarity: 1.0,
            },
        ];
        assert!(build_suggestions(&ambiguous, None)[0].contains("exactly one"));
    }
}
