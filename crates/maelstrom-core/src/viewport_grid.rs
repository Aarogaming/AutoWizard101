//! `viewport_grid`: Normalized 2D spatial coordinate scaling, 3x3 pane partitioning,
//! and resolution-invariant REAL <-> REDUCED projection.
//!
//! Provides the mathematical foundation for Maelstrom's zero-copy frame subscription
//! and multi-resolution capture/interaction pipeline.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.vision.viewport-grid",
        inputs: &["viewport"],
        outputs: &["pane-rects", "scaled-points"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Integer 2D screen coordinate (`i32` pixel space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}

impl PixelPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Integer 2D screen rectangle (`i32` pixel space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PixelRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Normalized 2D coordinate in unit space `[0.0, 1.0]`.
/// Invariant: `u` (horizontal) and `v` (vertical) are clamped to [0.0, 1.0].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedPoint {
    pub u: f32,
    pub v: f32,
}

impl NormalizedPoint {
    pub const fn new_clamped(u: f32, v: f32) -> Self {
        let u_clamped = if u < 0.0 {
            0.0
        } else if u > 1.0 {
            1.0
        } else {
            u
        };
        let v_clamped = if v < 0.0 {
            0.0
        } else if v > 1.0 {
            1.0
        } else {
            v
        };
        Self {
            u: u_clamped,
            v: v_clamped,
        }
    }

    /// Projects this normalized coordinate to integer pixel coordinates given viewport dimensions.
    pub fn to_pixel(&self, width: u32, height: u32) -> (u32, u32) {
        if width == 0 || height == 0 {
            return (0, 0);
        }
        let x = ((self.u * width as f32).round() as u32).min(width.saturating_sub(1));
        let y = ((self.v * height as f32).round() as u32).min(height.saturating_sub(1));
        (x, y)
    }

    /// Constructs a normalized coordinate from discrete pixel coordinates and viewport dimensions.
    pub fn from_pixel(x: u32, y: u32, width: u32, height: u32) -> Self {
        if width <= 1 || height <= 1 {
            return Self { u: 0.0, v: 0.0 };
        }
        let u = (x as f32) / (width as f32);
        let v = (y as f32) / (height as f32);
        Self::new_clamped(u, v)
    }
}

/// Normalized 2D bounding rectangle in unit space `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub u_min: f32,
    pub v_min: f32,
    pub u_max: f32,
    pub v_max: f32,
}

impl NormalizedRect {
    pub const fn new(u_min: f32, v_min: f32, u_max: f32, v_max: f32) -> Self {
        Self {
            u_min,
            v_min,
            u_max,
            v_max,
        }
    }

    pub fn center(&self) -> NormalizedPoint {
        NormalizedPoint::new_clamped(
            (self.u_min + self.u_max) * 0.5,
            (self.v_min + self.v_max) * 0.5,
        )
    }

    pub fn width(&self) -> f32 {
        (self.u_max - self.u_min).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.v_max - self.v_min).max(0.0)
    }

    pub fn contains(&self, point: NormalizedPoint) -> bool {
        point.u >= self.u_min
            && point.u <= self.u_max
            && point.v >= self.v_min
            && point.v <= self.v_max
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.u_min <= other.u_max
            && self.u_max >= other.u_min
            && self.v_min <= other.v_max
            && self.v_max >= other.v_min
    }

    /// Converts normalized bounds to pixel bounding rectangle `(x, y, width, height)`.
    pub fn to_pixel_rect(&self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        if width == 0 || height == 0 {
            return (0, 0, 0, 0);
        }
        let x = (self.u_min * width as f32).round() as u32;
        let y = (self.v_min * height as f32).round() as u32;
        let w = ((self.width() * width as f32).round() as u32).max(1);
        let h = ((self.height() * height as f32).round() as u32).max(1);
        (
            x.min(width.saturating_sub(1)),
            y.min(height.saturating_sub(1)),
            w.min(width - x.min(width)),
            h.min(height - y.min(height)),
        )
    }
}

/// The 3x3 canonical screen partition grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GridPane3x3 {
    TopLeft,      // Chat, Notifications, Server realm indicator
    TopCenter,    // Boss nameplates, Dialogue box, Compass header
    TopRight,     // Minimap, Compass radar, Zone title
    MidLeft,      // Left sidewalk / Mob patrol lane
    Center,       // Playfield, Combat circle, Wizard avatar
    MidRight,     // Right sidewalk / Mob patrol lane / Entity roster
    BottomLeft,   // Health & Mana orbs, Pet energy, Potion count
    BottomCenter, // Combat spell deck, Action timer, Interaction prompt (X)
    BottomRight,  // Spellbook menu, Maelstrom grimoire dock
}

impl GridPane3x3 {
    pub const ALL: [GridPane3x3; 9] = [
        GridPane3x3::TopLeft,
        GridPane3x3::TopCenter,
        GridPane3x3::TopRight,
        GridPane3x3::MidLeft,
        GridPane3x3::Center,
        GridPane3x3::MidRight,
        GridPane3x3::BottomLeft,
        GridPane3x3::BottomCenter,
        GridPane3x3::BottomRight,
    ];

    /// Returns the normalized bounding rectangle for this grid pane.
    pub fn normalized_bounds(&self) -> NormalizedRect {
        const ONE_THIRD: f32 = 1.0 / 3.0;
        const TWO_THIRDS: f32 = 2.0 / 3.0;

        match self {
            GridPane3x3::TopLeft => NormalizedRect::new(0.0, 0.0, ONE_THIRD, ONE_THIRD),
            GridPane3x3::TopCenter => NormalizedRect::new(ONE_THIRD, 0.0, TWO_THIRDS, ONE_THIRD),
            GridPane3x3::TopRight => NormalizedRect::new(TWO_THIRDS, 0.0, 1.0, ONE_THIRD),

            GridPane3x3::MidLeft => NormalizedRect::new(0.0, ONE_THIRD, ONE_THIRD, TWO_THIRDS),
            GridPane3x3::Center => {
                NormalizedRect::new(ONE_THIRD, ONE_THIRD, TWO_THIRDS, TWO_THIRDS)
            }
            GridPane3x3::MidRight => NormalizedRect::new(TWO_THIRDS, ONE_THIRD, 1.0, TWO_THIRDS),

            GridPane3x3::BottomLeft => NormalizedRect::new(0.0, TWO_THIRDS, ONE_THIRD, 1.0),
            GridPane3x3::BottomCenter => {
                NormalizedRect::new(ONE_THIRD, TWO_THIRDS, TWO_THIRDS, 1.0)
            }
            GridPane3x3::BottomRight => NormalizedRect::new(TWO_THIRDS, TWO_THIRDS, 1.0, 1.0),
        }
    }

    /// Determines which pane contains a given normalized point.
    pub fn from_point(point: NormalizedPoint) -> Self {
        const ONE_THIRD: f32 = 1.0 / 3.0;
        const TWO_THIRDS: f32 = 2.0 / 3.0;

        let col = if point.u < ONE_THIRD {
            0
        } else if point.u < TWO_THIRDS {
            1
        } else {
            2
        };
        let row = if point.v < ONE_THIRD {
            0
        } else if point.v < TWO_THIRDS {
            1
        } else {
            2
        };

        match (row, col) {
            (0, 0) => GridPane3x3::TopLeft,
            (0, 1) => GridPane3x3::TopCenter,
            (0, 2) => GridPane3x3::TopRight,
            (1, 0) => GridPane3x3::MidLeft,
            (1, 1) => GridPane3x3::Center,
            (1, 2) => GridPane3x3::MidRight,
            (2, 0) => GridPane3x3::BottomLeft,
            (2, 1) => GridPane3x3::BottomCenter,
            _ => GridPane3x3::BottomRight,
        }
    }

    /// Returns all grid panes intersected by a normalized bounding box.
    pub fn panes_intersecting(rect: &NormalizedRect) -> Vec<GridPane3x3> {
        let mut result = Vec::with_capacity(9);
        for pane in Self::ALL {
            if pane.normalized_bounds().intersects(rect) {
                result.push(pane);
            }
        }
        result
    }
}

/// View fidelity specification determining frame resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewFidelity {
    /// Full original physical capture resolution (e.g. 2544x1372 or 1920x1080).
    Real { width: u32, height: u32 },
    /// Downsampled resolution preserving aspect ratio (e.g. 1280x720 or 640x360).
    Reduced { width: u32, height: u32 },
}

impl ViewFidelity {
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            ViewFidelity::Real { width, height } => (*width, *height),
            ViewFidelity::Reduced { width, height } => (*width, *height),
        }
    }
}

/// Linked dual-resolution scaling coordinator.
/// Ensures detections in reduced frames project with sub-pixel fidelity to real click coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportScaler {
    pub real_size: (u32, u32),
    pub reduced_size: (u32, u32),
}

impl ViewportScaler {
    pub const fn new(real_size: (u32, u32), reduced_size: (u32, u32)) -> Self {
        Self {
            real_size,
            reduced_size,
        }
    }

    /// Maps a discrete coordinate from REDUCED view space to physical REAL window coordinates.
    pub fn reduced_to_real_pixel(&self, x: u32, y: u32) -> (u32, u32) {
        let norm = NormalizedPoint::from_pixel(x, y, self.reduced_size.0, self.reduced_size.1);
        norm.to_pixel(self.real_size.0, self.real_size.1)
    }

    /// Maps a discrete coordinate from REAL window space to REDUCED view space.
    pub fn real_to_reduced_pixel(&self, x: u32, y: u32) -> (u32, u32) {
        let norm = NormalizedPoint::from_pixel(x, y, self.real_size.0, self.real_size.1);
        norm.to_pixel(self.reduced_size.0, self.reduced_size.1)
    }

    /// Projects a normalized target point to native Win32 screen client dispatch pixels.
    pub fn normalized_to_real_pixel(&self, point: NormalizedPoint) -> (u32, u32) {
        point.to_pixel(self.real_size.0, self.real_size.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalized_point_clamping() {
        let p1 = NormalizedPoint::new_clamped(-0.5, 1.5);
        assert_eq!(p1.u, 0.0);
        assert_eq!(p1.v, 1.0);

        let p2 = NormalizedPoint::new_clamped(0.42, 0.88);
        assert_eq!(p2.u, 0.42);
        assert_eq!(p2.v, 0.88);
    }

    #[test]
    fn test_pixel_to_normalized_roundtrip() {
        let width = 1920;
        let height = 1080;
        let original_x = 960;
        let original_y = 540;

        let norm = NormalizedPoint::from_pixel(original_x, original_y, width, height);
        assert!((norm.u - 0.5).abs() < 0.001);
        assert!((norm.v - 0.5).abs() < 0.001);

        let (x, y) = norm.to_pixel(width, height);
        assert_eq!(x, original_x);
        assert_eq!(y, original_y);
    }

    #[test]
    fn test_grid_pane_bounds_and_partitioning() {
        // Center pane contains (0.5, 0.5)
        let center_pt = NormalizedPoint::new_clamped(0.5, 0.5);
        assert_eq!(GridPane3x3::from_point(center_pt), GridPane3x3::Center);

        // Top-left contains (0.1, 0.1)
        let top_left_pt = NormalizedPoint::new_clamped(0.1, 0.1);
        assert_eq!(GridPane3x3::from_point(top_left_pt), GridPane3x3::TopLeft);

        // Bottom-right contains (0.9, 0.9)
        let bottom_right_pt = NormalizedPoint::new_clamped(0.9, 0.9);
        assert_eq!(
            GridPane3x3::from_point(bottom_right_pt),
            GridPane3x3::BottomRight
        );
    }

    #[test]
    fn test_panes_intersecting_bounding_box() {
        // A box spanning top-left across to center
        let rect = NormalizedRect::new(0.2, 0.2, 0.4, 0.4);
        let panes = GridPane3x3::panes_intersecting(&rect);

        assert!(panes.contains(&GridPane3x3::TopLeft));
        assert!(panes.contains(&GridPane3x3::TopCenter));
        assert!(panes.contains(&GridPane3x3::MidLeft));
        assert!(panes.contains(&GridPane3x3::Center));
        assert!(!panes.contains(&GridPane3x3::BottomRight));
    }

    #[test]
    fn test_viewport_scaler_reduced_to_real_projection() {
        // 2544x1372 native real window, downsampled 640x360 reduced view
        let scaler = ViewportScaler::new((2544, 1372), (640, 360));

        // Click at center of reduced view (320, 180) -> should map to center of real view (1272, 686)
        let (real_x, real_y) = scaler.reduced_to_real_pixel(320, 180);
        assert!((real_x as i32 - 1272).abs() <= 2);
        assert!((real_y as i32 - 686).abs() <= 2);

        // Click at top-right corner of reduced view
        let (corner_x, corner_y) = scaler.reduced_to_real_pixel(640, 0);
        assert_eq!(corner_x, 2543);
        assert_eq!(corner_y, 0);
    }
}
