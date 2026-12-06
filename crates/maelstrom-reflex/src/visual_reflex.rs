//! `visual_reflex`: High-speed, zero-allocation visual state and motion detector.
//!
//! Operates directly on borrowed `PaneSlice` scanlines extracted from `SpatialFrameRing`
//! via `PaneSubscriptionBroker`. Extracts high-level epistemic facts (visual quiet/motion,
//! loading screens, vitals gauge fill levels, and combat deck presence) to feed
//! `DispatchSupervisor` and domain decision engines without heap reallocations.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.motion-and-gauges",
        inputs: &["pane-slice"],
        outputs: &["motion-metric", "loading-state", "gauge-fill"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::pane_subscription::{PaneSlice, PixelFormat};
use maelstrom_core::viewport_grid::NormalizedRect;

/// Perceived luminance weights conforming to Rec. 601 (scaled to integer arithmetic).
const LUMA_R: u32 = 299;
const LUMA_G: u32 = 587;
const LUMA_B: u32 = 114;

/// Computes integer perceived luminance (0..=255) from RGB channels.
#[inline(always)]
pub fn rgb_to_luminance(r: u8, g: u8, b: u8) -> u8 {
    ((u32::from(r) * LUMA_R + u32::from(g) * LUMA_G + u32::from(b) * LUMA_B) / 1000) as u8
}

/// Helper to read an RGB triplet at local `(local_x, local_y)` inside a `PaneSlice`.
/// Returns `None` if coordinates exceed the sub-pane bounds.
#[inline]
pub fn sample_slice_rgb(slice: &PaneSlice, local_x: u32, local_y: u32) -> Option<(u8, u8, u8)> {
    if local_x >= slice.width || local_y >= slice.height {
        return None;
    }

    let bpp = slice.format.bytes_per_pixel();
    let abs_x = slice.x + local_x;
    let abs_y = slice.y + local_y;
    let parent_stride = slice.parent_width as usize * bpp;
    let offset = (abs_y as usize * parent_stride) + (abs_x as usize * bpp);

    if offset + bpp > slice.parent_buffer.len() {
        return None;
    }

    match slice.format {
        PixelFormat::Bgra8 => {
            let b = slice.parent_buffer[offset];
            let g = slice.parent_buffer[offset + 1];
            let r = slice.parent_buffer[offset + 2];
            Some((r, g, b))
        }
        PixelFormat::Rgba8 => {
            let r = slice.parent_buffer[offset];
            let g = slice.parent_buffer[offset + 1];
            let b = slice.parent_buffer[offset + 2];
            Some((r, g, b))
        }
        PixelFormat::Rgb8 => {
            let r = slice.parent_buffer[offset];
            let g = slice.parent_buffer[offset + 1];
            let b = slice.parent_buffer[offset + 2];
            Some((r, g, b))
        }
    }
}

// ---------------------------------------------------------------------------
// Visual Quiet & Motion Estimator
// ---------------------------------------------------------------------------

/// Metric describing frame-to-frame visual displacement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionMetric {
    /// Mean absolute difference in luminance across sampled grid probes (0.0..=255.0).
    pub mean_delta: f32,
    /// Maximum absolute delta observed across any individual probe point.
    pub max_delta: u8,
    /// Whether the mean delta is strictly below the configured quiet threshold.
    pub is_quiet: bool,
}

/// Fixed-size grid sample buffer for zero-alloc temporal motion estimation.
const MOTION_GRID_DIM: usize = 16;
const MOTION_SAMPLES: usize = MOTION_GRID_DIM * MOTION_GRID_DIM; // 256 probes

/// Zero-allocation temporal difference observer for measuring visual quiet.
#[derive(Debug, Clone)]
pub struct VisualQuietEstimator {
    /// Cached probe luminances from the previous frame.
    previous_grid: [u8; MOTION_SAMPLES],
    /// Whether a baseline frame has been registered.
    has_baseline: bool,
    /// Mean delta threshold below which the scene is considered quiet.
    pub quiet_threshold: f32,
}

impl Default for VisualQuietEstimator {
    fn default() -> Self {
        Self::new(3.0)
    }
}

impl VisualQuietEstimator {
    /// Creates a new quiet estimator with the specified mean delta threshold (e.g. 3.0 out of 255).
    pub fn new(quiet_threshold: f32) -> Self {
        Self {
            previous_grid: [0u8; MOTION_SAMPLES],
            has_baseline: false,
            quiet_threshold: quiet_threshold.max(0.1),
        }
    }

    /// Resets the baseline (forcing the next frame to initialize without flagging motion).
    pub fn reset(&mut self) {
        self.has_baseline = false;
        self.previous_grid = [0u8; MOTION_SAMPLES];
    }

    /// Evaluates motion between the current pane slice and the previous baseline.
    pub fn compute_motion(&mut self, slice: &PaneSlice) -> MotionMetric {
        if slice.width == 0 || slice.height == 0 {
            return MotionMetric {
                mean_delta: 0.0,
                max_delta: 0,
                is_quiet: true,
            };
        }

        let step_x = (slice.width / (MOTION_GRID_DIM as u32)).max(1);
        let step_y = (slice.height / (MOTION_GRID_DIM as u32)).max(1);

        let mut current_grid = [0u8; MOTION_SAMPLES];
        let mut total_delta: u32 = 0;
        let mut max_delta: u8 = 0;

        for gy in 0..MOTION_GRID_DIM {
            let ly = (gy as u32 * step_y).min(slice.height - 1);
            for gx in 0..MOTION_GRID_DIM {
                let lx = (gx as u32 * step_x).min(slice.width - 1);
                let idx = gy * MOTION_GRID_DIM + gx;

                let luma = sample_slice_rgb(slice, lx, ly)
                    .map(|(r, g, b)| rgb_to_luminance(r, g, b))
                    .unwrap_or(0);

                current_grid[idx] = luma;

                if self.has_baseline {
                    let diff = luma.abs_diff(self.previous_grid[idx]);
                    total_delta += u32::from(diff);
                    if diff > max_delta {
                        max_delta = diff;
                    }
                }
            }
        }

        if !self.has_baseline {
            self.previous_grid = current_grid;
            self.has_baseline = true;
            return MotionMetric {
                mean_delta: 0.0,
                max_delta: 0,
                is_quiet: true,
            };
        }

        self.previous_grid = current_grid;
        let mean_delta = total_delta as f32 / (MOTION_SAMPLES as f32);
        let is_quiet = mean_delta <= self.quiet_threshold;

        MotionMetric {
            mean_delta,
            max_delta,
            is_quiet,
        }
    }
}

// ---------------------------------------------------------------------------
// Loading Screen & Black Frame Detector
// ---------------------------------------------------------------------------

/// Detects loading screens or black transition frames across pane slices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadingScreenDetector {
    /// Maximum mean luminance to be classified as a black/loading fade.
    pub black_threshold: f32,
    /// Maximum standard deviation of luminance to be classified as uniform color loading screen.
    pub max_uniformity_std_dev: f32,
}

impl Default for LoadingScreenDetector {
    fn default() -> Self {
        Self {
            black_threshold: 16.0,
            max_uniformity_std_dev: 4.0,
        }
    }
}

impl LoadingScreenDetector {
    /// Creates a loading screen detector with custom thresholds.
    pub fn new(black_threshold: f32, max_uniformity_std_dev: f32) -> Self {
        Self {
            black_threshold,
            max_uniformity_std_dev,
        }
    }

    /// Evaluates if the pane slice represents an active loading or transition screen.
    /// Returns `(is_loading, mean_luminance, confidence)`.
    pub fn evaluate(&self, slice: &PaneSlice) -> (bool, f32, f32) {
        if slice.width == 0 || slice.height == 0 {
            return (false, 0.0, 0.0);
        }

        const SAMPLES_PER_AXIS: u32 = 8;
        const TOTAL_SAMPLES: u32 = SAMPLES_PER_AXIS * SAMPLES_PER_AXIS;

        let step_x = (slice.width / SAMPLES_PER_AXIS).max(1);
        let step_y = (slice.height / SAMPLES_PER_AXIS).max(1);

        let mut sum_luma: u32 = 0;
        let mut samples = [0u8; (TOTAL_SAMPLES) as usize];
        let mut count = 0;

        for sy in 0..SAMPLES_PER_AXIS {
            let ly = (sy * step_y).min(slice.height - 1);
            for sx in 0..SAMPLES_PER_AXIS {
                let lx = (sx * step_x).min(slice.width - 1);
                let luma = sample_slice_rgb(slice, lx, ly)
                    .map(|(r, g, b)| rgb_to_luminance(r, g, b))
                    .unwrap_or(0);
                samples[count] = luma;
                sum_luma += u32::from(luma);
                count += 1;
            }
        }

        let mean = sum_luma as f32 / count as f32;

        // Check 1: Near black screen (fade out / loading)
        if mean <= self.black_threshold {
            let confidence = (1.0 - (mean / self.black_threshold)).clamp(0.5, 1.0);
            return (true, mean, confidence);
        }

        // Check 2: High spatial uniformity (e.g. solid backdrop)
        let variance: f32 = samples
            .iter()
            .map(|&s| {
                let diff = s as f32 - mean;
                diff * diff
            })
            .sum::<f32>()
            / count as f32;
        let std_dev = variance.sqrt();

        if std_dev <= self.max_uniformity_std_dev && mean < 60.0 {
            let confidence = (1.0 - (std_dev / self.max_uniformity_std_dev)).clamp(0.5, 0.95);
            return (true, mean, confidence);
        }

        (false, mean, 0.0)
    }
}

// ---------------------------------------------------------------------------
// Vitals Globe Gauge Estimator (Health, Mana, Energy)
// ---------------------------------------------------------------------------

/// Identifies the vitals fluid type being estimated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GaugeKind {
    /// Red dominance: Health globe.
    Health,
    /// Blue dominance: Mana globe.
    Mana,
    /// Golden / Green dominance: Energy globe or potion.
    Energy,
}

/// Evaluated reading of a vitals globe gauge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaugeReading {
    /// Estimated fluid fill level from 0.0 (empty) to 1.0 (full).
    pub fill_ratio: f32,
    /// Detection confidence (0.0..=1.0) based on color match clarity.
    pub confidence: f32,
}

/// Estimates fluid fill levels using vertical scanline color dominance probing.
#[derive(Debug, Clone, Copy)]
pub struct GlobeGaugeEstimator {
    pub kind: GaugeKind,
}

impl GlobeGaugeEstimator {
    pub const fn new(kind: GaugeKind) -> Self {
        Self { kind }
    }

    /// Evaluates the fill ratio of a globe within a sub-pane region.
    ///
    /// Probes vertically from bottom (`v_max`) to top (`v_min`) along multiple columns.
    pub fn estimate_fill(&self, slice: &PaneSlice, bounds_norm: NormalizedRect) -> GaugeReading {
        let x_start = (bounds_norm.u_min * slice.width as f32) as u32;
        let x_end = (bounds_norm.u_max * slice.width as f32).min(slice.width as f32) as u32;
        let y_start = (bounds_norm.v_min * slice.height as f32) as u32;
        let y_end = (bounds_norm.v_max * slice.height as f32).min(slice.height as f32) as u32;

        if x_end <= x_start || y_end <= y_start {
            return GaugeReading {
                fill_ratio: 0.0,
                confidence: 0.0,
            };
        }

        let width = x_end - x_start;
        let height = y_end - y_start;

        // Sample 5 vertical probe columns across the center of the globe
        let col_offsets = [0.25f32, 0.375, 0.5, 0.625, 0.75];
        let mut total_fill_ratio = 0.0f32;
        let mut valid_columns = 0;
        let mut total_fluid_samples = 0;
        let mut total_samples = 0;

        for &frac_x in &col_offsets {
            let probe_x = x_start + (frac_x * width as f32) as u32;
            let mut col_fluid_count = 0;
            let num_steps = 32;

            for step in 0..num_steps {
                // Scan from bottom to top
                let frac_y = 1.0 - (step as f32 / num_steps as f32);
                let probe_y = y_start + (frac_y * height as f32) as u32;

                if let Some((r, g, b)) = sample_slice_rgb(slice, probe_x, probe_y) {
                    total_samples += 1;
                    if self.is_fluid_color(r, g, b) {
                        col_fluid_count += 1;
                        total_fluid_samples += 1;
                    }
                }
            }

            let col_ratio = col_fluid_count as f32 / num_steps as f32;
            total_fill_ratio += col_ratio;
            valid_columns += 1;
        }

        if valid_columns == 0 || total_samples == 0 {
            return GaugeReading {
                fill_ratio: 0.0,
                confidence: 0.0,
            };
        }

        let mean_fill = (total_fill_ratio / valid_columns as f32).clamp(0.0, 1.0);
        let confidence = if total_fluid_samples > 0 {
            0.85
        } else {
            0.70 // Empty globe detection
        };

        GaugeReading {
            fill_ratio: mean_fill,
            confidence,
        }
    }

    /// Verifies if an RGB sample matches the target fluid's chromatic dominance.
    #[inline]
    fn is_fluid_color(&self, r: u8, g: u8, b: u8) -> bool {
        match self.kind {
            GaugeKind::Health => {
                // Red dominates over green and blue
                r >= 80 && r > ((g as u16 * 13) / 10) as u8 && r > ((b as u16 * 13) / 10) as u8
            }
            GaugeKind::Mana => {
                // Blue dominates over red and green
                b >= 80 && b > ((r as u16 * 13) / 10) as u8 && b > ((g as u16 * 13) / 10) as u8
            }
            GaugeKind::Energy => {
                // Green / Yellow dominance
                g >= 70 && g > ((b as u16 * 12) / 10) as u8 && (r >= 60 || g > r)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Combat UI / Deck Presence Detector
// ---------------------------------------------------------------------------

/// Visual evaluation of combat UI presence in `BottomCenter`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatVisualState {
    /// Whether the combat card deck hand area is detected.
    pub deck_visible: bool,
    /// Whether the pass button chromatic signature is detected.
    pub pass_button_visible: bool,
    /// Overall confidence of combat UI presence (0.0..=1.0).
    pub confidence: f32,
}

/// Detects combat deck and action buttons in `GridPane3x3::BottomCenter`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CombatUiDetector;

impl CombatUiDetector {
    /// Analyzes `BottomCenter` pane slice to detect active spell hand or pass button.
    pub fn detect_combat_ui(&self, slice: &PaneSlice) -> CombatVisualState {
        if slice.width == 0 || slice.height == 0 {
            return CombatVisualState {
                deck_visible: false,
                pass_button_visible: false,
                confidence: 0.0,
            };
        }

        // Wizard101 combat spell hand has distinctive parchment/gold border and card edges:
        // u in [0.1, 0.9], v in [0.2, 0.8] of BottomCenter pane
        let mut parchment_count = 0;
        let mut total_samples = 0;

        let num_x = 10;
        let num_y = 6;
        let step_x = slice.width / num_x;
        let step_y = slice.height / num_y;

        for iy in 1..num_y {
            let ly = iy * step_y;
            for ix in 1..num_x {
                let lx = ix * step_x;
                if let Some((r, g, b)) = sample_slice_rgb(slice, lx, ly) {
                    total_samples += 1;
                    // Parchment/card gold-brown color profile: r > g > b, r in 120..=245, b < 160
                    if r >= 120 && g >= 95 && r > g && g > b && b < 160 {
                        parchment_count += 1;
                    }
                }
            }
        }

        let parchment_ratio = if total_samples > 0 {
            parchment_count as f32 / total_samples as f32
        } else {
            0.0
        };

        // Pass button is near bottom-left of the spell hand deck
        let pass_btn_detected = self.check_button_region(slice, 0.15, 0.70, 0.35, 0.90);

        let deck_visible = parchment_ratio >= 0.25;
        let confidence = if deck_visible && pass_btn_detected {
            0.95
        } else if deck_visible {
            0.80
        } else if pass_btn_detected {
            0.60
        } else {
            0.0
        };

        CombatVisualState {
            deck_visible,
            pass_button_visible: pass_btn_detected,
            confidence,
        }
    }

    fn check_button_region(
        &self,
        slice: &PaneSlice,
        u_min: f32,
        v_min: f32,
        u_max: f32,
        v_max: f32,
    ) -> bool {
        let x_start = (u_min * slice.width as f32) as u32;
        let x_end = (u_max * slice.width as f32).min(slice.width as f32) as u32;
        let y_start = (v_min * slice.height as f32) as u32;
        let y_end = (v_max * slice.height as f32).min(slice.height as f32) as u32;

        let mut button_color_count = 0;
        let mut samples = 0;

        for y in (y_start..y_end).step_by(4) {
            for x in (x_start..x_end).step_by(4) {
                if let Some((r, g, b)) = sample_slice_rgb(slice, x, y) {
                    samples += 1;
                    // Buttons have amber/gold trim with high red/green and low blue
                    if r > 140 && g > 110 && b < 100 {
                        button_color_count += 1;
                    }
                }
            }
        }

        if samples > 0 {
            (button_color_count as f32 / samples as f32) >= 0.20
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Interact Prompt ("Press X to Talk") Detector
// ---------------------------------------------------------------------------

/// Visual classification result for the W101 interaction prompt banner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InteractPromptVisualState {
    /// Whether an interaction prompt (e.g. "Press X to Talk") is detected.
    pub prompt_visible: bool,
    /// Confidence of the detection (0.0..=1.0).
    pub confidence: f32,
    /// Ratio of gold keycap/border pixels detected in the candidate region.
    pub gold_badge_ratio: f32,
    /// Ratio of parchment banner background pixels detected in the candidate region.
    pub banner_ratio: f32,
}

/// Zero-allocation visual classifier for detecting W101 interaction prompts ("Press X to Talk").
///
/// In Wizard101, proximity to NPCs, sigils, or interactable props triggers a prompt
/// banner near the lower-center of the screen (`GridPane3x3::Center` bottom or `GridPane3x3::BottomCenter` top).
/// The prompt features:
/// 1. A distinctive gold/amber 'X' badge ($R \in [175, 255], G \in [135, 225], B \in [10, 120]$ with $R > G$ and $G > B$).
/// 2. A parchment/wood banner ribbon background ($R \in [150, 245], G \in [120, 215], B \in [60, 170]$).
/// 3. Dark outline / ink contrast pixels for the letter 'X' ($R < 90, G < 90, B < 90$).
#[derive(Debug, Clone)]
pub struct InteractPromptDetector {
    /// Target candidate normalized rect within the pane slice (default: [0.25, 0.60] to [0.75, 0.95]).
    pub candidate_region: NormalizedRect,
    /// Minimum gold badge pixel ratio required for detection.
    pub min_gold_ratio: f32,
    /// Minimum parchment banner pixel ratio required for detection.
    pub min_banner_ratio: f32,
}

impl Default for InteractPromptDetector {
    fn default() -> Self {
        Self {
            candidate_region: NormalizedRect::new(0.25, 0.60, 0.75, 0.95),
            min_gold_ratio: 0.05,
            min_banner_ratio: 0.12,
        }
    }
}

impl InteractPromptDetector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates a candidate pane slice (e.g. `Center` or `BottomCenter`) for an active interaction prompt.
    pub fn detect_prompt(&self, slice: &PaneSlice) -> InteractPromptVisualState {
        if slice.width == 0 || slice.height == 0 {
            return InteractPromptVisualState {
                prompt_visible: false,
                confidence: 0.0,
                gold_badge_ratio: 0.0,
                banner_ratio: 0.0,
            };
        }

        let x_start = (self.candidate_region.u_min * slice.width as f32) as u32;
        let x_end =
            (self.candidate_region.u_max * slice.width as f32).min(slice.width as f32) as u32;
        let y_start = (self.candidate_region.v_min * slice.height as f32) as u32;
        let y_end =
            (self.candidate_region.v_max * slice.height as f32).min(slice.height as f32) as u32;

        if x_start >= x_end || y_start >= y_end {
            return InteractPromptVisualState {
                prompt_visible: false,
                confidence: 0.0,
                gold_badge_ratio: 0.0,
                banner_ratio: 0.0,
            };
        }

        let mut gold_badge_count = 0;
        let mut banner_count = 0;
        let mut text_ink_count = 0;
        let mut total_samples = 0;

        let step_x = ((x_end - x_start) / 12).max(1);
        let step_y = ((y_end - y_start) / 8).max(1);

        for y in (y_start..y_end).step_by(step_y as usize) {
            for x in (x_start..x_end).step_by(step_x as usize) {
                if let Some((r, g, b)) = sample_slice_rgb(slice, x, y) {
                    total_samples += 1;

                    // Gold badge: vibrant gold/amber with high R and G, low B
                    if r >= 175 && g >= 135 && r > g && g >= b.saturating_add(60) && b < 80 {
                        gold_badge_count += 1;
                    }
                    // Parchment banner: warm parchment tones
                    else if r >= 150 && g >= 120 && r >= g && g > b && (75..=175).contains(&b) {
                        banner_count += 1;
                    }
                    // Text / icon stroke ink: dark pixels
                    else if r < 90 && g < 90 && b < 90 {
                        text_ink_count += 1;
                    }
                }
            }
        }

        if total_samples == 0 {
            return InteractPromptVisualState {
                prompt_visible: false,
                confidence: 0.0,
                gold_badge_ratio: 0.0,
                banner_ratio: 0.0,
            };
        }

        let gold_ratio = gold_badge_count as f32 / total_samples as f32;
        let banner_ratio = banner_count as f32 / total_samples as f32;
        let ink_ratio = text_ink_count as f32 / total_samples as f32;

        let has_gold = gold_ratio >= self.min_gold_ratio;
        let has_banner = banner_ratio >= self.min_banner_ratio;
        let has_ink = ink_ratio >= 0.03;

        let prompt_visible = has_gold && (has_banner || has_ink);
        let confidence = if has_gold && has_banner && has_ink {
            0.95
        } else if has_gold && (has_banner || has_ink) {
            0.80
        } else if has_gold || (has_banner && has_ink) {
            0.40
        } else {
            0.0
        };

        InteractPromptVisualState {
            prompt_visible,
            confidence,
            gold_badge_ratio: gold_ratio,
            banner_ratio,
        }
    }
}

// ---------------------------------------------------------------------------
// NPC Dialogue Window Detector
// ---------------------------------------------------------------------------

/// Visual classification result for the W101 NPC dialogue conversation window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialogueVisualState {
    /// Whether an NPC dialogue window is actively presented.
    pub dialogue_visible: bool,
    /// Whether the advance icon/text ("Click or Press Space to continue") is detected.
    pub advance_prompt_visible: bool,
    /// Confidence of the detection (0.0..=1.0).
    pub confidence: f32,
    /// Ratio of dialogue parchment fill across the window body.
    pub parchment_ratio: f32,
    /// Ratio of dark dialogue text ink strokes.
    pub text_ink_ratio: f32,
}

/// Zero-allocation visual classifier for detecting active NPC dialogue windows.
///
/// In Wizard101, engaging an NPC displays a large parchment speech frame in the lower
/// third of the screen (`BottomCenter`, flanked by portrait and advance prompts).
/// Crucially, during dialogue:
/// 1. The combat spell hand deck and combat pass button are ABSENT.
/// 2. The lower third features broad parchment backing ($R \in [160, 250], G \in [130, 220], B \in [70, 175]$).
/// 3. Dark dialogue text ink lines are distributed across the speech area.
/// 4. An advance cue/prompt is present in the lower right of the dialogue bubble.
#[derive(Debug, Clone, Default)]
pub struct DialogueWindowDetector;

impl DialogueWindowDetector {
    pub fn new() -> Self {
        Self
    }

    /// Evaluates the `BottomCenter` pane slice to detect an active NPC dialogue box.
    pub fn detect_dialogue(&self, slice: &PaneSlice) -> DialogueVisualState {
        if slice.width == 0 || slice.height == 0 {
            return DialogueVisualState {
                dialogue_visible: false,
                advance_prompt_visible: false,
                confidence: 0.0,
                parchment_ratio: 0.0,
                text_ink_ratio: 0.0,
            };
        }

        // Sample across the dialogue body: u in [0.10, 0.90], v in [0.15, 0.85]
        let x_start = (0.10 * slice.width as f32) as u32;
        let x_end = (0.90 * slice.width as f32).min(slice.width as f32) as u32;
        let y_start = (0.15 * slice.height as f32) as u32;
        let y_end = (0.85 * slice.height as f32).min(slice.height as f32) as u32;

        let num_x = 12;
        let num_y = 8;
        let step_x = ((x_end - x_start) / num_x).max(1);
        let step_y = ((y_end - y_start) / num_y).max(1);

        let mut parchment_count = 0;
        let mut text_ink_count = 0;
        let mut total_samples = 0;

        for y in (y_start..y_end).step_by(step_y as usize) {
            for x in (x_start..x_end).step_by(step_x as usize) {
                if let Some((r, g, b)) = sample_slice_rgb(slice, x, y) {
                    total_samples += 1;
                    // Dialogue parchment: warm parchment tones
                    if r >= 160 && g >= 130 && r >= g && g > b && (70..=175).contains(&b) {
                        parchment_count += 1;
                    }
                    // Text ink: dark brown or black text strokes
                    else if r < 85 && g < 75 && b < 75 {
                        text_ink_count += 1;
                    }
                }
            }
        }

        let parchment_ratio = if total_samples > 0 {
            parchment_count as f32 / total_samples as f32
        } else {
            0.0
        };

        let text_ink_ratio = if total_samples > 0 {
            text_ink_count as f32 / total_samples as f32
        } else {
            0.0
        };

        // Advance prompt check in the bottom-right corner of the bubble: u in [0.70, 0.95], v in [0.65, 0.92]
        let advance_prompt_visible = self.check_advance_prompt(slice);

        // Dialogue requires substantial parchment body (>= 25%) and readable text ink (>= 3%)
        let dialogue_visible = parchment_ratio >= 0.25 && text_ink_ratio >= 0.03;

        let confidence = if dialogue_visible && advance_prompt_visible {
            0.95
        } else if dialogue_visible {
            0.80
        } else if parchment_ratio >= 0.20 && advance_prompt_visible {
            0.65
        } else {
            0.0
        };

        DialogueVisualState {
            dialogue_visible,
            advance_prompt_visible,
            confidence,
            parchment_ratio,
            text_ink_ratio,
        }
    }

    fn check_advance_prompt(&self, slice: &PaneSlice) -> bool {
        let x_start = (0.70 * slice.width as f32) as u32;
        let x_end = (0.95 * slice.width as f32).min(slice.width as f32) as u32;
        let y_start = (0.65 * slice.height as f32) as u32;
        let y_end = (0.92 * slice.height as f32).min(slice.height as f32) as u32;

        let mut cue_pixels = 0;
        let mut samples = 0;

        for y in (y_start..y_end).step_by(3) {
            for x in (x_start..x_end).step_by(3) {
                if let Some((r, g, b)) = sample_slice_rgb(slice, x, y) {
                    samples += 1;
                    // Yellow/gold prompt arrow or space icon
                    if r > 160 && g > 130 && b < 110 {
                        cue_pixels += 1;
                    }
                }
            }
        }

        if samples > 0 {
            (cue_pixels as f32 / samples as f32) >= 0.10
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Unified Pane Visual Observer
// ---------------------------------------------------------------------------

/// Aggregate observation emitted for a single pane slice.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneVisualObservation {
    pub pane: maelstrom_core::GridPane3x3,
    pub motion: MotionMetric,
    pub is_loading: bool,
    pub loading_confidence: f32,
    pub combat_state: Option<CombatVisualState>,
    pub interact_state: Option<InteractPromptVisualState>,
    pub dialogue_state: Option<DialogueVisualState>,
    pub vitals_reading: Option<GaugeReading>,
}

/// Unified visual reflex engine maintaining temporal baselines and detectors.
#[derive(Debug, Clone)]
pub struct VisualReflexEngine {
    pub quiet_estimator: VisualQuietEstimator,
    pub loading_detector: LoadingScreenDetector,
    pub combat_detector: CombatUiDetector,
    pub interact_detector: InteractPromptDetector,
    pub dialogue_detector: DialogueWindowDetector,
    pub health_gauge: GlobeGaugeEstimator,
    pub mana_gauge: GlobeGaugeEstimator,
}

impl Default for VisualReflexEngine {
    fn default() -> Self {
        Self {
            quiet_estimator: VisualQuietEstimator::default(),
            loading_detector: LoadingScreenDetector::default(),
            combat_detector: CombatUiDetector,
            interact_detector: InteractPromptDetector::default(),
            dialogue_detector: DialogueWindowDetector::default(),
            health_gauge: GlobeGaugeEstimator::new(GaugeKind::Health),
            mana_gauge: GlobeGaugeEstimator::new(GaugeKind::Mana),
        }
    }
}

impl VisualReflexEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Processes an incoming pane slice and produces an aggregate visual observation.
    pub fn process_pane(&mut self, slice: &PaneSlice) -> PaneVisualObservation {
        let motion = self.quiet_estimator.compute_motion(slice);
        let (is_loading, _, loading_confidence) = self.loading_detector.evaluate(slice);

        let combat_state = if slice.pane == maelstrom_core::GridPane3x3::BottomCenter {
            Some(self.combat_detector.detect_combat_ui(slice))
        } else {
            None
        };

        let interact_state = if slice.pane == maelstrom_core::GridPane3x3::Center {
            Some(self.interact_detector.detect_prompt(slice))
        } else {
            None
        };

        let dialogue_state = if slice.pane == maelstrom_core::GridPane3x3::BottomCenter {
            Some(self.dialogue_detector.detect_dialogue(slice))
        } else {
            None
        };

        let vitals_reading = match slice.pane {
            maelstrom_core::GridPane3x3::BottomLeft => {
                // Health globe in BottomLeft
                Some(
                    self.health_gauge
                        .estimate_fill(slice, NormalizedRect::new(0.1, 0.1, 0.9, 0.9)),
                )
            }
            maelstrom_core::GridPane3x3::BottomRight => {
                // Mana globe in BottomRight
                Some(
                    self.mana_gauge
                        .estimate_fill(slice, NormalizedRect::new(0.1, 0.1, 0.9, 0.9)),
                )
            }
            _ => None,
        };

        PaneVisualObservation {
            pane: slice.pane,
            motion,
            is_loading,
            loading_confidence,
            combat_state,
            interact_state,
            dialogue_state,
            vitals_reading,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::GridPane3x3;

    fn create_test_frame_buffer(
        width: u32,
        height: u32,
        format: PixelFormat,
        fill_color: (u8, u8, u8),
    ) -> Vec<u8> {
        let bpp = format.bytes_per_pixel();
        let mut buf = vec![0u8; width as usize * height as usize * bpp];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let offset = (y * width as usize + x) * bpp;
                match format {
                    PixelFormat::Bgra8 => {
                        buf[offset] = fill_color.2; // B
                        buf[offset + 1] = fill_color.1; // G
                        buf[offset + 2] = fill_color.0; // R
                        buf[offset + 3] = 255;
                    }
                    PixelFormat::Rgba8 => {
                        buf[offset] = fill_color.0; // R
                        buf[offset + 1] = fill_color.1; // G
                        buf[offset + 2] = fill_color.2; // B
                        buf[offset + 3] = 255;
                    }
                    PixelFormat::Rgb8 => {
                        buf[offset] = fill_color.0;
                        buf[offset + 1] = fill_color.1;
                        buf[offset + 2] = fill_color.2;
                    }
                }
            }
        }
        buf
    }

    #[test]
    fn test_rgb_to_luminance() {
        assert_eq!(rgb_to_luminance(0, 0, 0), 0);
        assert_eq!(rgb_to_luminance(255, 255, 255), 255);
        assert_eq!(rgb_to_luminance(255, 0, 0), 76);
        assert_eq!(rgb_to_luminance(0, 255, 0), 149);
        assert_eq!(rgb_to_luminance(0, 0, 255), 29);
    }

    #[test]
    fn test_sample_slice_rgb_formats() {
        for format in [PixelFormat::Bgra8, PixelFormat::Rgba8, PixelFormat::Rgb8] {
            let buffer = create_test_frame_buffer(100, 100, format, (120, 80, 40));
            let slice = PaneSlice {
                pane: GridPane3x3::Center,
                x: 10,
                y: 10,
                width: 50,
                height: 50,
                parent_width: 100,
                format,
                parent_buffer: &buffer,
            };

            let rgb = sample_slice_rgb(&slice, 5, 5).expect("Valid sample point");
            assert_eq!(rgb, (120, 80, 40));

            // Out of bounds sample returns None
            assert!(sample_slice_rgb(&slice, 50, 50).is_none());
        }
    }

    #[test]
    fn test_visual_quiet_estimator_static_vs_moving() {
        let mut estimator = VisualQuietEstimator::new(2.0);
        let buf1 = create_test_frame_buffer(60, 60, PixelFormat::Bgra8, (100, 100, 100));
        let slice1 = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 60,
            height: 60,
            parent_width: 60,
            format: PixelFormat::Bgra8,
            parent_buffer: &buf1,
        };

        // Frame 1: establishes baseline
        let m1 = estimator.compute_motion(&slice1);
        assert!(m1.is_quiet);
        assert_eq!(m1.mean_delta, 0.0);

        // Frame 2: identical static scene -> quiet
        let m2 = estimator.compute_motion(&slice1);
        assert!(m2.is_quiet);
        assert_eq!(m2.mean_delta, 0.0);

        // Frame 3: large scene change -> motion detected, not quiet
        let buf2 = create_test_frame_buffer(60, 60, PixelFormat::Bgra8, (200, 200, 200));
        let slice2 = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 60,
            height: 60,
            parent_width: 60,
            format: PixelFormat::Bgra8,
            parent_buffer: &buf2,
        };
        let m3 = estimator.compute_motion(&slice2);
        assert!(!m3.is_quiet);
        assert!(m3.mean_delta > 50.0);
        assert!(m3.max_delta > 50);
    }

    #[test]
    fn test_loading_screen_detector() {
        let detector = LoadingScreenDetector::default();

        // 1. Black loading screen
        let black_buf = create_test_frame_buffer(60, 60, PixelFormat::Bgra8, (5, 5, 5));
        let black_slice = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 60,
            height: 60,
            parent_width: 60,
            format: PixelFormat::Bgra8,
            parent_buffer: &black_buf,
        };
        let (is_loading, mean, conf) = detector.evaluate(&black_slice);
        assert!(is_loading);
        assert!(mean < 10.0);
        assert!(conf > 0.5);

        // 2. Normal game scene (bright and textured)
        let normal_buf = create_test_frame_buffer(60, 60, PixelFormat::Bgra8, (120, 150, 80));
        let normal_slice = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 60,
            height: 60,
            parent_width: 60,
            format: PixelFormat::Bgra8,
            parent_buffer: &normal_buf,
        };
        let (is_loading2, _, _) = detector.evaluate(&normal_slice);
        assert!(!is_loading2);
    }

    #[test]
    fn test_vitals_health_and_mana_globe_fill() {
        let health_estimator = GlobeGaugeEstimator::new(GaugeKind::Health);
        let mana_estimator = GlobeGaugeEstimator::new(GaugeKind::Mana);

        // Create a 100x100 buffer with bottom 60% red (health) and top 40% dark background
        let mut health_buf = vec![0u8; 100 * 100 * 4];
        for y in 0..100 {
            for x in 0..100 {
                let offset = (y * 100 + x) * 4;
                if y >= 40 {
                    // Fluid bottom half: strong red
                    health_buf[offset] = 20; // B
                    health_buf[offset + 1] = 20; // G
                    health_buf[offset + 2] = 220; // R
                    health_buf[offset + 3] = 255;
                } else {
                    // Empty top half: dark glass
                    health_buf[offset] = 30;
                    health_buf[offset + 1] = 30;
                    health_buf[offset + 2] = 30;
                    health_buf[offset + 3] = 255;
                }
            }
        }

        let slice = PaneSlice {
            pane: GridPane3x3::BottomLeft,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &health_buf,
        };

        let reading =
            health_estimator.estimate_fill(&slice, NormalizedRect::new(0.0, 0.0, 1.0, 1.0));
        assert!(
            reading.fill_ratio >= 0.55 && reading.fill_ratio <= 0.65,
            "Expected ~60% fill, got {}",
            reading.fill_ratio
        );
        assert!(reading.confidence >= 0.8);

        // Mana estimator on health globe should detect near 0% fill
        let mana_reading =
            mana_estimator.estimate_fill(&slice, NormalizedRect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(mana_reading.fill_ratio, 0.0);
    }

    #[test]
    fn test_combat_ui_detector() {
        let detector = CombatUiDetector;

        // Create synthetic parchment deck buffer
        let mut deck_buf = vec![0u8; 100 * 100 * 4];
        for y in 0..100 {
            for x in 0..100 {
                let offset = (y * 100 + x) * 4;
                if y >= 20 && y <= 80 {
                    // Parchment color: R=200, G=160, B=90
                    deck_buf[offset] = 90; // B
                    deck_buf[offset + 1] = 160; // G
                    deck_buf[offset + 2] = 200; // R
                    deck_buf[offset + 3] = 255;
                }
            }
        }

        let slice = PaneSlice {
            pane: GridPane3x3::BottomCenter,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &deck_buf,
        };

        let state = detector.detect_combat_ui(&slice);
        assert!(state.deck_visible);
        assert!(state.confidence >= 0.8);
    }

    #[test]
    fn test_unified_visual_reflex_engine() {
        let mut engine = VisualReflexEngine::new();
        let buf = create_test_frame_buffer(100, 100, PixelFormat::Bgra8, (200, 30, 30));
        let slice = PaneSlice {
            pane: GridPane3x3::BottomLeft,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &buf,
        };

        let obs = engine.process_pane(&slice);
        assert_eq!(obs.pane, GridPane3x3::BottomLeft);
        assert!(obs.motion.is_quiet);
        assert!(!obs.is_loading);
        assert!(obs.vitals_reading.is_some());
        assert!(obs.vitals_reading.unwrap().fill_ratio > 0.9);
    }

    #[test]
    fn test_interact_prompt_detector() {
        let detector = InteractPromptDetector::default();

        // 1. Plain background: no prompt
        let plain_buf = create_test_frame_buffer(100, 100, PixelFormat::Bgra8, (80, 100, 120));
        let plain_slice = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &plain_buf,
        };
        let rep_plain = detector.detect_prompt(&plain_slice);
        assert!(!rep_plain.prompt_visible);
        assert_eq!(rep_plain.confidence, 0.0);

        // 2. Synthetic frame with prompt banner and golden badge
        let mut prompt_buf = plain_buf.clone();
        for y in 65..90 {
            for x in 30..70 {
                let offset = (y * 100 + x) * 4;
                // Parchment ribbon background
                prompt_buf[offset] = 100; // B
                prompt_buf[offset + 1] = 160; // G
                prompt_buf[offset + 2] = 200; // R
                prompt_buf[offset + 3] = 255;
            }
        }
        for y in 68..85 {
            for x in 35..50 {
                let offset = (y * 100 + x) * 4;
                // Vibrant gold badge: R=230, G=180, B=40
                prompt_buf[offset] = 40; // B
                prompt_buf[offset + 1] = 180; // G
                prompt_buf[offset + 2] = 230; // R
                prompt_buf[offset + 3] = 255;
            }
        }
        for y in 73..78 {
            for x in 40..45 {
                let offset = (y * 100 + x) * 4;
                // Dark 'X' stroke: R=20, G=20, B=20
                prompt_buf[offset] = 20;
                prompt_buf[offset + 1] = 20;
                prompt_buf[offset + 2] = 20;
                prompt_buf[offset + 3] = 255;
            }
        }

        let prompt_slice = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &prompt_buf,
        };
        let rep_prompt = detector.detect_prompt(&prompt_slice);
        assert!(rep_prompt.prompt_visible);
        assert!(rep_prompt.confidence >= 0.80);
        assert!(rep_prompt.gold_badge_ratio > 0.05);
    }

    #[test]
    fn test_dialogue_window_detector() {
        let detector = DialogueWindowDetector::new();

        // 1. Plain frame: no dialogue
        let plain_buf = create_test_frame_buffer(100, 100, PixelFormat::Bgra8, (50, 50, 50));
        let plain_slice = PaneSlice {
            pane: GridPane3x3::BottomCenter,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &plain_buf,
        };
        let rep_plain = detector.detect_dialogue(&plain_slice);
        assert!(!rep_plain.dialogue_visible);

        // 2. Synthetic dialogue window: parchment background + dark text ink + advance prompt
        let mut dlg_buf = plain_buf.clone();
        for y in 20..80 {
            for x in 15..85 {
                let offset = (y * 100 + x) * 4;
                // Dialogue parchment: R=210, G=175, B=120
                dlg_buf[offset] = 120; // B
                dlg_buf[offset + 1] = 175; // G
                dlg_buf[offset + 2] = 210; // R
                dlg_buf[offset + 3] = 255;
            }
        }
        // Text ink strokes
        for line_y in [35, 45, 55] {
            for y in line_y..(line_y + 3) {
                for x in 25..75 {
                    let offset = (y * 100 + x) * 4;
                    dlg_buf[offset] = 30;
                    dlg_buf[offset + 1] = 30;
                    dlg_buf[offset + 2] = 30;
                }
            }
        }
        // Advance prompt cue in lower right
        for y in 68..80 {
            for x in 72..84 {
                let offset = (y * 100 + x) * 4;
                dlg_buf[offset] = 50; // B
                dlg_buf[offset + 1] = 180; // G
                dlg_buf[offset + 2] = 220; // R
            }
        }

        let dlg_slice = PaneSlice {
            pane: GridPane3x3::BottomCenter,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            parent_width: 100,
            format: PixelFormat::Bgra8,
            parent_buffer: &dlg_buf,
        };
        let rep_dlg = detector.detect_dialogue(&dlg_slice);
        assert!(rep_dlg.dialogue_visible);
        assert!(rep_dlg.advance_prompt_visible);
        assert!(rep_dlg.confidence >= 0.80);
    }
}
