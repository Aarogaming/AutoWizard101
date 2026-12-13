//! `normalized_interaction`: Resolution-invariant interaction scaling,
//! viewport canvas mapping, and humanized kinematic actuation synthesis.
//!
//! Bridges normalized agent reasoning (`[0.0, 1.0]`, 3x3 panes) with physical
//! Win32 client coordinates, accounting for DPI scaling, safe margins, and
//! aspect-ratio letterboxing/pillarboxing. Synthesizes humanized `KinematicPlan`
//! trajectories (WindMouse / Bézier) with Fitts's law timing and stochastic jitter.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.input.normalized-scaling",
        inputs: &["normalized-points", "viewport"],
        outputs: &["pixel-actions"],
        subscribes: &[crate::data_service::DataTopic::Actions],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use core::fmt;
use serde::{Deserialize, Serialize};

use crate::kinematics::{
    sample_target_in_rect, BezierConfig, BezierTrajectoryGenerator, FastPrng, FittsLawModel,
    KinematicPlan, Point2D, WindMouseConfig, WindMouseGenerator,
};
use crate::viewport_grid::{GridPane3x3, NormalizedPoint, NormalizedRect};

/// Errors encountered during normalized interaction scaling or trajectory synthesis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InteractionError {
    PointOutOfBounds {
        x: f64,
        y: f64,
        max_w: f64,
        max_h: f64,
    },
    ZeroDimensionViewport,
    DeadzoneViolation,
    KinematicsFailure(String),
}

impl fmt::Display for InteractionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PointOutOfBounds { x, y, max_w, max_h } => {
                write!(
                    f,
                    "Point ({:.1}, {:.1}) is out of viewport bounds ({:.1}x{:.1})",
                    x, y, max_w, max_h
                )
            }
            Self::ZeroDimensionViewport => write!(f, "Interaction viewport has zero dimension"),
            Self::DeadzoneViolation => {
                write!(
                    f,
                    "Point falls within excluded safety deadzone or pillarbox"
                )
            }
            Self::KinematicsFailure(msg) => write!(f, "Kinematics generation failure: {}", msg),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for InteractionError {}

/// Physical viewport configuration for the target application window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InteractionViewport {
    pub client_width: u32,
    pub client_height: u32,
    pub dpi_scale: f64,
    pub safe_margin_px: u32,
    pub aspect_ratio: Option<(u32, u32)>,
}

impl InteractionViewport {
    pub fn new(client_width: u32, client_height: u32) -> Self {
        Self {
            client_width,
            client_height,
            dpi_scale: 1.0,
            safe_margin_px: 0,
            aspect_ratio: None,
        }
    }

    pub fn with_dpi(mut self, dpi_scale: f64) -> Self {
        self.dpi_scale = if dpi_scale > 0.0 { dpi_scale } else { 1.0 };
        self
    }

    pub fn with_safe_margin(mut self, margin_px: u32) -> Self {
        self.safe_margin_px = margin_px;
        self
    }

    pub fn with_aspect_ratio(mut self, aspect_w: u32, aspect_h: u32) -> Self {
        if aspect_w > 0 && aspect_h > 0 {
            self.aspect_ratio = Some((aspect_w, aspect_h));
        }
        self
    }

    /// Computes the active virtual canvas rectangle `(offset_x, offset_y, width, height)`
    /// accounting for safe margins and aspect ratio letterbox/pillarbox (in unscaled client pixels).
    pub fn active_canvas(&self) -> (f64, f64, f64, f64) {
        let margin = self.safe_margin_px as f64;
        let usable_w = (self.client_width as f64 - 2.0 * margin).max(1.0);
        let usable_h = (self.client_height as f64 - 2.0 * margin).max(1.0);

        match self.aspect_ratio {
            None => (margin, margin, usable_w, usable_h),
            Some((aw, ah)) => {
                let target_ratio = (aw as f64) / (ah as f64);
                let current_ratio = usable_w / usable_h;

                if current_ratio > target_ratio {
                    // Pillarboxed: window is wider than target ratio (bars on left/right)
                    let canvas_w = usable_h * target_ratio;
                    let offset_x = margin + (usable_w - canvas_w) * 0.5;
                    (offset_x, margin, canvas_w, usable_h)
                } else {
                    // Letterboxed: window is taller than target ratio (bars on top/bottom)
                    let canvas_h = usable_w / target_ratio;
                    let offset_y = margin + (usable_h - canvas_h) * 0.5;
                    (margin, offset_y, usable_w, canvas_h)
                }
            }
        }
    }
}

/// Kinematic motion profile used for cursor traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionProfile {
    /// WindMouse physics simulation: non-linear path with gravity and wind drift.
    WindMouse,
    /// Minimum-jerk cubic Bézier curve with Fitts's law bell-shaped velocity profile.
    Bezier,
}

/// Normalizes and scales agent interactions into physical cursor movements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalizedInteractionScaler {
    viewport: InteractionViewport,
}

impl NormalizedInteractionScaler {
    pub fn new(viewport: InteractionViewport) -> Self {
        Self { viewport }
    }

    pub fn viewport(&self) -> &InteractionViewport {
        &self.viewport
    }

    pub fn set_viewport(&mut self, viewport: InteractionViewport) {
        self.viewport = viewport;
    }

    /// Projects a normalized point `[0.0, 1.0]` into physical client pixels (`Point2D`).
    pub fn normalized_to_physical(&self, pt: NormalizedPoint) -> Point2D {
        let (ox, oy, cw, ch) = self.viewport.active_canvas();
        let px = ox + (pt.u as f64) * cw;
        let py = oy + (pt.v as f64) * ch;
        Point2D::new(px * self.viewport.dpi_scale, py * self.viewport.dpi_scale)
    }

    /// Projects physical client pixels (`Point2D`) back into normalized unit space `[0.0, 1.0]`.
    /// Returns `None` if the coordinate falls outside the active canvas (e.g. in pillarbox/letterbox).
    pub fn physical_to_normalized(&self, pt: Point2D) -> Option<NormalizedPoint> {
        let unscaled_x = pt.x / self.viewport.dpi_scale;
        let unscaled_y = pt.y / self.viewport.dpi_scale;
        let (ox, oy, cw, ch) = self.viewport.active_canvas();

        if unscaled_x < ox || unscaled_x > (ox + cw) || unscaled_y < oy || unscaled_y > (oy + ch) {
            return None;
        }

        let u = ((unscaled_x - ox) / cw) as f32;
        let v = ((unscaled_y - oy) / ch) as f32;
        Some(NormalizedPoint::new_clamped(u, v))
    }

    /// Converts a sub-pane local normalized coordinate `[0.0, 1.0]` into a global normalized point.
    pub fn pane_local_to_global(
        &self,
        pane: GridPane3x3,
        local_pt: NormalizedPoint,
    ) -> NormalizedPoint {
        let bounds = pane.normalized_bounds();
        let u = bounds.u_min + (local_pt.u * bounds.width());
        let v = bounds.v_min + (local_pt.v * bounds.height());
        NormalizedPoint::new_clamped(u, v)
    }

    /// Converts a sub-pane local normalized coordinate directly into physical screen pixels.
    pub fn pane_local_to_physical(&self, pane: GridPane3x3, local_pt: NormalizedPoint) -> Point2D {
        let global = self.pane_local_to_global(pane, local_pt);
        self.normalized_to_physical(global)
    }

    /// Identifies which `GridPane3x3` a physical coordinate falls into, and its local normalized offset.
    pub fn physical_to_pane_local(&self, pt: Point2D) -> Option<(GridPane3x3, NormalizedPoint)> {
        let global_norm = self.physical_to_normalized(pt)?;
        let pane = GridPane3x3::from_point(global_norm);
        let bounds = pane.normalized_bounds();
        let local_u = if bounds.width() > 0.0 {
            ((global_norm.u - bounds.u_min) / bounds.width()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let local_v = if bounds.height() > 0.0 {
            ((global_norm.v - bounds.v_min) / bounds.height()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some((pane, NormalizedPoint::new_clamped(local_u, local_v)))
    }

    /// Samples a humanized target inside a normalized bounding box (card, button, reticle)
    /// using Gaussian jitter centered on the box with safe edge margin clamping.
    pub fn sample_target_in_rect(
        &self,
        rect: &NormalizedRect,
        margin_ratio: f64,
        rng: &mut FastPrng,
    ) -> Point2D {
        let top_left =
            self.normalized_to_physical(NormalizedPoint::new_clamped(rect.u_min, rect.v_min));
        let bottom_right =
            self.normalized_to_physical(NormalizedPoint::new_clamped(rect.u_max, rect.v_max));
        let w = (bottom_right.x - top_left.x).abs().max(1.0);
        let h = (bottom_right.y - top_left.y).abs().max(1.0);
        let min_x = top_left.x.min(bottom_right.x);
        let min_y = top_left.y.min(bottom_right.y);

        sample_target_in_rect(min_x, min_y, w, h, margin_ratio, rng)
    }

    /// Plans a human-like kinematic movement from `current_pos` (physical pixels)
    /// to a normalized target coordinate `target`, applying Fitts's law timing and chosen motion profile.
    pub fn plan_motion(
        &self,
        current_pos: Point2D,
        target: NormalizedPoint,
        profile: MotionProfile,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        if self.viewport.client_width == 0 || self.viewport.client_height == 0 {
            return Err(InteractionError::ZeroDimensionViewport);
        }

        let physical_target = self.normalized_to_physical(target);
        if !self.is_safe_physical_point(physical_target) {
            return Err(InteractionError::PointOutOfBounds {
                x: physical_target.x,
                y: physical_target.y,
                max_w: (self.viewport.client_width as f64) * self.viewport.dpi_scale,
                max_h: (self.viewport.client_height as f64) * self.viewport.dpi_scale,
            });
        }

        let plan = match profile {
            MotionProfile::WindMouse => {
                let config = WindMouseConfig::default();
                WindMouseGenerator::generate_path(current_pos, physical_target, &config, rng)
            }
            MotionProfile::Bezier => {
                let dist = current_pos.distance(&physical_target);
                // Fitts's law: target width ~ 30px typical UI button
                let duration = FittsLawModel::new(150.0, 100.0).calculate_duration_ms(dist, 30.0);
                let config = BezierConfig::default();
                BezierTrajectoryGenerator::generate_trajectory(
                    current_pos,
                    physical_target,
                    duration,
                    &config,
                    rng,
                )
            }
        };

        Ok(plan)
    }

    /// Plans a continuous card-drag trajectory from `start` normalized coordinate to `end` normalized coordinate.
    pub fn plan_drag(
        &self,
        start: NormalizedPoint,
        end: NormalizedPoint,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        if self.viewport.client_width == 0 || self.viewport.client_height == 0 {
            return Err(InteractionError::ZeroDimensionViewport);
        }

        let p_start = self.normalized_to_physical(start);
        let p_end = self.normalized_to_physical(end);

        if !self.is_safe_physical_point(p_start) {
            return Err(InteractionError::PointOutOfBounds {
                x: p_start.x,
                y: p_start.y,
                max_w: (self.viewport.client_width as f64) * self.viewport.dpi_scale,
                max_h: (self.viewport.client_height as f64) * self.viewport.dpi_scale,
            });
        }
        if !self.is_safe_physical_point(p_end) {
            return Err(InteractionError::PointOutOfBounds {
                x: p_end.x,
                y: p_end.y,
                max_w: (self.viewport.client_width as f64) * self.viewport.dpi_scale,
                max_h: (self.viewport.client_height as f64) * self.viewport.dpi_scale,
            });
        }

        // Drags use smooth Bezier motion with realistic duration and extended release dwell
        let dist = p_start.distance(&p_end);
        let duration = FittsLawModel::new(220.0, 140.0).calculate_duration_ms(dist, 50.0);
        let config = BezierConfig::default();
        let mut plan =
            BezierTrajectoryGenerator::generate_trajectory(p_start, p_end, duration, &config, rng);
        plan.dwell_ms = rng.next_range_f64(70.0, 150.0);
        Ok(plan)
    }

    /// Verifies if a physical point is strictly within authorized client window bounds.
    pub fn is_safe_physical_point(&self, pt: Point2D) -> bool {
        let max_w = (self.viewport.client_width as f64) * self.viewport.dpi_scale;
        let max_h = (self.viewport.client_height as f64) * self.viewport.dpi_scale;
        pt.x >= 0.0 && pt.x <= max_w && pt.y >= 0.0 && pt.y <= max_h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_interaction_viewport_canvas_standard() {
        let vp = InteractionViewport::new(1920, 1080).with_safe_margin(10);
        let (ox, oy, cw, ch) = vp.active_canvas();

        assert_eq!(ox, 10.0);
        assert_eq!(oy, 10.0);
        assert_eq!(cw, 1900.0);
        assert_eq!(ch, 1060.0);
    }

    #[test]
    fn test_interaction_viewport_pillarboxing() {
        // 2560x1080 (21:9 ultrawide) locked to 16:9 aspect ratio
        let vp = InteractionViewport::new(2560, 1080).with_aspect_ratio(16, 9);
        let (ox, oy, cw, ch) = vp.active_canvas();

        // 1080 * (16/9) = 1920 canvas width
        assert_eq!(ch, 1080.0);
        assert_eq!(cw, 1920.0);
        assert_eq!(oy, 0.0);
        // (2560 - 1920) / 2 = 320 horizontal pillarbox offset
        assert_eq!(ox, 320.0);
    }

    #[test]
    fn test_interaction_viewport_letterboxing() {
        // 1920x1200 (16:10) locked to 16:9 aspect ratio
        let vp = InteractionViewport::new(1920, 1200).with_aspect_ratio(16, 9);
        let (ox, oy, cw, ch) = vp.active_canvas();

        // 1920 / (16/9) = 1080 canvas height
        assert_eq!(cw, 1920.0);
        assert_eq!(ch, 1080.0);
        assert_eq!(ox, 0.0);
        // (1200 - 1080) / 2 = 60 vertical letterbox offset
        assert_eq!(oy, 60.0);
    }

    #[test]
    fn test_normalized_to_physical_roundtrip() {
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        let orig = NormalizedPoint::new_clamped(0.25, 0.75);
        let physical = scaler.normalized_to_physical(orig);
        assert_eq!(physical.x, 480.0);
        assert_eq!(physical.y, 810.0);

        let back = scaler.physical_to_normalized(physical).unwrap();
        assert!((back.u - orig.u).abs() < 1e-5);
        assert!((back.v - orig.v).abs() < 1e-5);
    }

    #[test]
    fn test_dpi_scaling() {
        let vp = InteractionViewport::new(1000, 1000).with_dpi(1.5);
        let scaler = NormalizedInteractionScaler::new(vp);

        let pt = NormalizedPoint::new_clamped(0.5, 0.5);
        let phys = scaler.normalized_to_physical(pt);
        assert_eq!(phys.x, 750.0);
        assert_eq!(phys.y, 750.0);

        let norm = scaler.physical_to_normalized(phys).unwrap();
        assert!((norm.u - 0.5).abs() < 1e-5);
        assert!((norm.v - 0.5).abs() < 1e-5);
    }

    #[test]
    fn test_subpane_local_to_physical_mapping() {
        let vp = InteractionViewport::new(900, 900);
        let scaler = NormalizedInteractionScaler::new(vp);

        // Center pane: [1/3, 2/3] in u and v -> [300, 600]
        // Local center (0.5, 0.5) inside Center pane -> physical (450, 450)
        let phys = scaler
            .pane_local_to_physical(GridPane3x3::Center, NormalizedPoint::new_clamped(0.5, 0.5));
        assert_eq!(phys.x, 450.0);
        assert_eq!(phys.y, 450.0);

        let (pane, local) = scaler.physical_to_pane_local(phys).unwrap();
        assert_eq!(pane, GridPane3x3::Center);
        assert!((local.u - 0.5).abs() < 1e-3);
        assert!((local.v - 0.5).abs() < 1e-3);
    }

    #[test]
    fn test_sample_target_in_normalized_rect() {
        let mut rng = FastPrng::new(42);
        let vp = InteractionViewport::new(1000, 1000);
        let scaler = NormalizedInteractionScaler::new(vp);

        let rect = NormalizedRect::new(0.4, 0.7, 0.6, 0.9);
        for _ in 0..20 {
            let sample = scaler.sample_target_in_rect(&rect, 0.1, &mut rng);
            // Physical bounding box is [400, 600] in x and [700, 900] in y
            assert!(sample.x >= 400.0 && sample.x <= 600.0);
            assert!(sample.y >= 700.0 && sample.y <= 900.0);
        }
    }

    #[test]
    fn test_plan_motion_wind_mouse_and_bezier() {
        let mut rng = FastPrng::new(1234);
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        let current = Point2D::new(100.0, 100.0);
        let target = NormalizedPoint::new_clamped(0.5, 0.5); // Physical (960, 540)

        // Test WindMouse
        let wm_plan = scaler
            .plan_motion(current, target, MotionProfile::WindMouse, &mut rng)
            .unwrap();
        assert!(!wm_plan.is_empty());
        assert_eq!(wm_plan.start_point().unwrap(), current);
        let wm_end = wm_plan.end_point().unwrap();
        assert!(wm_end.distance(&Point2D::new(960.0, 540.0)) < 1.0);

        // Test Bezier
        let bz_plan = scaler
            .plan_motion(current, target, MotionProfile::Bezier, &mut rng)
            .unwrap();
        assert!(!bz_plan.is_empty());
        assert_eq!(bz_plan.start_point().unwrap(), current);
        let bz_end = bz_plan.end_point().unwrap();
        assert!(bz_end.distance(&Point2D::new(960.0, 540.0)) < 1e-4);
        assert!(bz_plan.total_duration_ms > 50.0);
    }

    #[test]
    fn test_plan_drag() {
        let mut rng = FastPrng::new(5678);
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        // Spell card drag: Bottom deck (0.5, 0.85) to duel circle (0.5, 0.40)
        let start = NormalizedPoint::new_clamped(0.5, 0.85);
        let end = NormalizedPoint::new_clamped(0.5, 0.40);

        let plan = scaler.plan_drag(start, end, &mut rng).unwrap();
        assert!(!plan.is_empty());
        assert!(
            plan.start_point()
                .unwrap()
                .distance(&Point2D::new(960.0, 918.0))
                < 1e-4
        );
        assert!(
            plan.end_point()
                .unwrap()
                .distance(&Point2D::new(960.0, 432.0))
                < 1e-4
        );
        assert!(plan.dwell_ms >= 70.0 && plan.dwell_ms <= 150.0);
    }

    #[test]
    fn test_safety_and_error_handling() {
        let mut rng = FastPrng::new(999);
        let vp = InteractionViewport::new(0, 0); // Invalid zero dimension
        let scaler = NormalizedInteractionScaler::new(vp);

        let err = scaler.plan_motion(
            Point2D::new(0.0, 0.0),
            NormalizedPoint::new_clamped(0.5, 0.5),
            MotionProfile::Bezier,
            &mut rng,
        );
        assert_eq!(err, Err(InteractionError::ZeroDimensionViewport));

        // Pillarbox deadzone test: 2560x1080 with 16:9 aspect lock
        let ultrawide_vp = InteractionViewport::new(2560, 1080).with_aspect_ratio(16, 9);
        let ultrawide_scaler = NormalizedInteractionScaler::new(ultrawide_vp);

        // Point at x = 100 is inside the left pillarbox (active canvas starts at 320)
        let deadzone_pt = Point2D::new(100.0, 540.0);
        assert_eq!(ultrawide_scaler.physical_to_normalized(deadzone_pt), None);
    }
}
