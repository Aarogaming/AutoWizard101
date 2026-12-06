//! `pane_signature`: Lightweight, resolution-invariant 3x3 pane visual signature matcher.
//!
//! Enables pixel-first UI state recognition ("does this pane look like the recorded
//! interact/menu/combat state?") without game-specific memory hooks.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.pane-signature",
        inputs: &["pane-slice"],
        outputs: &["signature-match"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::pane_subscription::PaneSlice;
use maelstrom_core::viewport_grid::GridPane3x3;

/// Compact visual fingerprint of a 3x3 pane (mean B, G, R channels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneSignature {
    pub pane: GridPane3x3,
    pub mean_b: u8,
    pub mean_g: u8,
    pub mean_r: u8,
}

impl PaneSignature {
    /// Computes the mean BGR signature of a `PaneSlice` with sub-sampling.
    pub fn from_slice(slice: &PaneSlice<'_>) -> Option<Self> {
        if slice.width == 0 || slice.height == 0 || slice.parent_buffer.is_empty() {
            return None;
        }
        let step_x = (slice.width / 8).max(1);
        let step_y = (slice.height / 8).max(1);
        let mut sum_b: u64 = 0;
        let mut sum_g: u64 = 0;
        let mut sum_r: u64 = 0;
        let mut count: u64 = 0;

        let mut y = 0;
        while y < slice.height {
            let mut x = 0;
            while x < slice.width {
                let px = slice.x + x;
                let py = slice.y + y;
                let idx = ((py * slice.parent_width + px) * 4) as usize;
                if idx + 2 < slice.parent_buffer.len() {
                    sum_b += slice.parent_buffer[idx] as u64;
                    sum_g += slice.parent_buffer[idx + 1] as u64;
                    sum_r += slice.parent_buffer[idx + 2] as u64;
                    count += 1;
                }
                x += step_x;
            }
            y += step_y;
        }

        if count == 0 {
            return None;
        }

        Some(Self {
            pane: slice.pane,
            mean_b: (sum_b / count) as u8,
            mean_g: (sum_g / count) as u8,
            mean_r: (sum_r / count) as u8,
        })
    }

    /// Returns true if `other` is within `tolerance` per channel.
    pub fn matches(&self, other: &Self, tolerance: u8) -> bool {
        self.pane == other.pane
            && self.mean_b.abs_diff(other.mean_b) <= tolerance
            && self.mean_g.abs_diff(other.mean_g) <= tolerance
            && self.mean_r.abs_diff(other.mean_r) <= tolerance
    }
}

/// Contract of `reflex.vision.pane-signature`: which 3x3 panes of two equal-size frames look alike.
pub struct ComparePanes;

/// Two caller-owned BGRA8 frames of one size.
pub struct PanePair<'a> {
    pub first: &'a [u8],
    pub second: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub tolerance: u8,
}

/// Answers [`ComparePanes`].
pub struct PaneComparer;

impl maelstrom_core::data_service::Capability for ComparePanes {
    const ID: &'static str = "reflex.vision.pane-signature";
    type Request<'a> = PanePair<'a>;
    type Response = Vec<GridPane3x3>;
}

impl maelstrom_core::data_service::CapabilityProvider<ComparePanes> for PaneComparer {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, pair: PanePair<'_>) -> Vec<GridPane3x3> {
        let signature = |buffer: &[u8], pane: GridPane3x3| {
            let (x, y, width, height) = pane
                .normalized_bounds()
                .to_pixel_rect(pair.width, pair.height);
            PaneSignature::from_slice(&PaneSlice {
                pane,
                x,
                y,
                width,
                height,
                parent_width: pair.width,
                format: crate::pane_subscription::PixelFormat::Bgra8,
                parent_buffer: buffer,
            })
        };
        // A pane that cannot be read in either frame is never reported alike.
        GridPane3x3::ALL
            .into_iter()
            .filter(
                |pane| match (signature(pair.first, *pane), signature(pair.second, *pane)) {
                    (Some(a), Some(b)) => a.matches(&b, pair.tolerance),
                    _ => false,
                },
            )
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane_subscription::PixelFormat;

    #[test]
    fn test_pane_signature_matches_similar_colors() {
        let mut buf = vec![0u8; 64 * 64 * 4];
        for px in buf.chunks_exact_mut(4) {
            px[0] = 40;
            px[1] = 180;
            px[2] = 220;
            px[3] = 255;
        }

        let slice = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width: 64,
            height: 64,
            parent_width: 64,
            format: PixelFormat::Bgra8,
            parent_buffer: &buf,
        };

        let sig = PaneSignature::from_slice(&slice).unwrap();
        let target = PaneSignature {
            pane: GridPane3x3::Center,
            mean_b: 42,
            mean_g: 178,
            mean_r: 221,
        };
        assert!(sig.matches(&target, 5));
        assert!(!sig.matches(&target, 1));
    }
}
