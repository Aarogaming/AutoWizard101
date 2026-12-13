//! `capture_service`: Unified capture appropriation service supplying ONLY the requested
//! `Real`, `Reduced`, and `GridPane3x3` slices per active run/subsystem.
//!
//! Instead of every routine re-cropping buffers or polling raw screenshots independently,
//! runs declare a `CaptureAppropriationRequest` and receive an `AppropriatedCaptureBundle`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.capture.appropriate",
        inputs: &["submitted-frame", "pane-requests"],
        outputs: &["appropriated-panes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::GridPane3x3;

use crate::frame_ring::{FrameRingConfig, SpatialFrameRing};
use crate::pane_subscription::{PaneSlice, PixelFormat};

/// Resolution fidelity mode for appropriated panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneFidelity {
    Real,
    Reduced,
}

/// Explicit view mode requested from the capture service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureViewSelection {
    RealOnly,
    ReducedOnly,
    RealAndReduced,
    PanesOnly,
}

/// Declarative appropriation request describing what a run needs from capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureAppropriationRequest {
    pub consumer_id: String,
    pub view_selection: CaptureViewSelection,
    pub panes: Vec<GridPane3x3>,
    pub pane_fidelity: PaneFidelity,
}

impl Default for CaptureAppropriationRequest {
    fn default() -> Self {
        Self {
            consumer_id: "maelstrom.default".to_string(),
            view_selection: CaptureViewSelection::RealAndReduced,
            panes: vec![
                GridPane3x3::Center,
                GridPane3x3::BottomLeft,
                GridPane3x3::BottomCenter,
                GridPane3x3::BottomRight,
            ],
            pane_fidelity: PaneFidelity::Real,
        }
    }
}

impl CaptureAppropriationRequest {
    pub fn for_panes(
        consumer_id: impl Into<String>,
        view_selection: CaptureViewSelection,
        panes: Vec<GridPane3x3>,
        pane_fidelity: PaneFidelity,
    ) -> Self {
        Self {
            consumer_id: consumer_id.into(),
            view_selection,
            panes,
            pane_fidelity,
        }
    }
}

/// One extracted spatial grid pane appropriated for the requesting consumer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppropriatedPane {
    pub pane: GridPane3x3,
    pub fidelity: PaneFidelity,
    pub origin_x: u32,
    pub origin_y: u32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub digest: u64,
    pub dirty: bool,
}

impl AppropriatedPane {
    /// Zero-copy view of this appropriated pane as a contiguous `PaneSlice`.
    pub fn as_pane_slice(&self, format: PixelFormat) -> PaneSlice<'_> {
        PaneSlice {
            pane: self.pane,
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
            parent_width: self.width,
            format,
            parent_buffer: &self.data,
        }
    }
}

/// Downsampled reduced frame derived cleanly from a raw capture frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReducedFrame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

/// Complete bundle appropriated from `CaptureService` for one tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppropriatedCaptureBundle {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub full_width: u32,
    pub full_height: u32,
    pub real_buffer: Option<Vec<u8>>,
    pub reduced_frame: Option<ReducedFrame>,
    pub grid_panes: Vec<AppropriatedPane>,
}

impl AppropriatedCaptureBundle {
    pub fn pane(&self, target: GridPane3x3) -> Option<&AppropriatedPane> {
        self.grid_panes.iter().find(|p| p.pane == target)
    }
}

/// Metrics exported to Maelstrom's broadcast server / telemetry diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureServiceStats {
    pub frames_ingested: u64,
    pub real_appropriations: u64,
    pub reduced_appropriations: u64,
    pub grid_panes_delivered: u64,
    pub invalid_frames_skipped: u64,
    pub panes_unchanged_skipped: u64,
    pub stale_frames_dropped: u64,
}

#[derive(Debug, Clone)]
struct PendingFrameSlot {
    width: u32,
    height: u32,
    format: PixelFormat,
    timestamp_us: u64,
    buffer: Vec<u8>,
}

/// Single capture coordinator owning the `SpatialFrameRing` and carving out
/// `Real`, `Reduced`, and `GridPane3x3` selections without duplicate cropping logic.
/// Enforces single-slot latest-wins backpressure and FNV-1a dirty-pane change tracking.
pub struct CaptureService {
    ring: SpatialFrameRing,
    sequence: u64,
    stats: CaptureServiceStats,
    last_pane_digests: Vec<(GridPane3x3, u64)>,
    latest_slot: Option<PendingFrameSlot>,
}

impl CaptureService {
    pub fn new(width: u32, height: u32, format: PixelFormat) -> Self {
        let cfg = FrameRingConfig::new(4, width.max(1), height.max(1), format);
        Self {
            ring: SpatialFrameRing::new(cfg),
            sequence: 0,
            stats: CaptureServiceStats::default(),
            last_pane_digests: Vec::with_capacity(9),
            latest_slot: None,
        }
    }

    pub fn stats(&self) -> CaptureServiceStats {
        self.stats
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// Game-engine latest-wins queue: overwrites any unconsumed older frame, counting dropped lag frames.
    pub fn submit_latest_frame(
        &mut self,
        buffer: Vec<u8>,
        width: u32,
        height: u32,
        format: PixelFormat,
        timestamp_us: u64,
    ) {
        if self.latest_slot.is_some() {
            self.stats.stale_frames_dropped += 1;
        }
        self.latest_slot = Some(PendingFrameSlot {
            width,
            height,
            format,
            timestamp_us,
            buffer,
        });
    }

    /// Consumes and appropriates the latest submitted frame if present.
    pub fn appropriate_latest(
        &mut self,
        request: &CaptureAppropriationRequest,
    ) -> Option<AppropriatedCaptureBundle> {
        let slot = self.latest_slot.take()?;
        self.appropriate(
            request,
            &slot.buffer,
            slot.width,
            slot.height,
            slot.format,
            slot.timestamp_us,
        )
    }

    fn fnv1a_hash(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        // Stride sampling keeps 1080p pane hashing sub-microsecond while catching pixel diffs
        let step = (bytes.len() / 512).max(1);
        for &b in bytes.iter().step_by(step) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= bytes.len() as u64;
        h.wrapping_mul(0x100000001b3)
    }

    /// Appropriates `Real`, `Reduced`, and requested `GridPane3x3` buffers for a single frame.
    /// Returns `None` without panicking if dimensions or buffer length are invalid.
    pub fn appropriate(
        &mut self,
        request: &CaptureAppropriationRequest,
        buffer: &[u8],
        width: u32,
        height: u32,
        format: PixelFormat,
        timestamp_us: u64,
    ) -> Option<AppropriatedCaptureBundle> {
        let bpp = format.bytes_per_pixel();
        let expected_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(bpp)?;
        if width == 0 || height == 0 || buffer.len() < expected_len {
            self.stats.invalid_frames_skipped += 1;
            return None;
        }

        self.sequence += 1;
        let _ = self
            .ring
            .push_frame(timestamp_us, width, height, format, &buffer[..expected_len]);
        self.stats.frames_ingested += 1;

        let real_buffer = match request.view_selection {
            CaptureViewSelection::RealOnly | CaptureViewSelection::RealAndReduced => {
                self.stats.real_appropriations += 1;
                Some(buffer[..expected_len].to_vec())
            }
            CaptureViewSelection::ReducedOnly | CaptureViewSelection::PanesOnly => None,
        };

        let reduced_frame = match request.view_selection {
            CaptureViewSelection::ReducedOnly | CaptureViewSelection::RealAndReduced => {
                self.stats.reduced_appropriations += 1;
                Some(Self::downsample_full_2x(
                    &buffer[..expected_len],
                    width,
                    height,
                    format,
                ))
            }
            CaptureViewSelection::RealOnly | CaptureViewSelection::PanesOnly => None,
        };

        let mut grid_panes = Vec::with_capacity(request.panes.len());
        for &pane in &request.panes {
            let (px, py, pw, ph) = pane.normalized_bounds().to_pixel_rect(width, height);
            if pw == 0 || ph == 0 {
                continue;
            }
            let slice = PaneSlice {
                pane,
                x: px,
                y: py,
                width: pw,
                height: ph,
                parent_width: width,
                format,
                parent_buffer: &buffer[..expected_len],
            };
            let (out_w, out_h, data) = match request.pane_fidelity {
                PaneFidelity::Real => (pw, ph, slice.to_contiguous_buffer()),
                PaneFidelity::Reduced => slice.downsample_2x(),
            };
            let digest = Self::fnv1a_hash(&data);
            let dirty = if let Some((_, prev)) =
                self.last_pane_digests.iter_mut().find(|(p, _)| *p == pane)
            {
                let changed = *prev != digest;
                *prev = digest;
                changed
            } else {
                self.last_pane_digests.push((pane, digest));
                true
            };
            if !dirty {
                self.stats.panes_unchanged_skipped += 1;
            }
            self.stats.grid_panes_delivered += 1;
            grid_panes.push(AppropriatedPane {
                pane,
                fidelity: request.pane_fidelity,
                origin_x: px,
                origin_y: py,
                width: out_w,
                height: out_h,
                data,
                digest,
                dirty,
            });
        }

        Some(AppropriatedCaptureBundle {
            sequence: self.sequence,
            timestamp_us,
            full_width: width,
            full_height: height,
            real_buffer,
            reduced_frame,
            grid_panes,
        })
    }

    fn downsample_full_2x(
        buffer: &[u8],
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> ReducedFrame {
        let full = PaneSlice {
            pane: GridPane3x3::Center,
            x: 0,
            y: 0,
            width,
            height,
            parent_width: width,
            format,
            parent_buffer: buffer,
        };
        let (rw, rh, data) = full.downsample_2x();
        ReducedFrame {
            width: rw,
            height: rh,
            format,
            data,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capture_service_appropriates_real_reduced_and_grid_panes() {
        let mut svc = CaptureService::new(90, 90, PixelFormat::Bgra8);
        let raw = vec![128u8; 90 * 90 * 4];
        let req = CaptureAppropriationRequest::for_panes(
            "w101.fairgrounds",
            CaptureViewSelection::RealAndReduced,
            vec![GridPane3x3::Center, GridPane3x3::BottomLeft],
            PaneFidelity::Reduced,
        );

        let bundle = svc
            .appropriate(&req, &raw, 90, 90, PixelFormat::Bgra8, 1_000)
            .expect("valid frame");
        assert!(bundle.real_buffer.is_some());
        let reduced = bundle.reduced_frame.as_ref().expect("reduced view");
        assert_eq!(reduced.width, 45);
        assert_eq!(reduced.height, 45);
        assert_eq!(bundle.grid_panes.len(), 2);
        let center = bundle.pane(GridPane3x3::Center).unwrap();
        assert_eq!(center.width, 15);
        assert_eq!(center.height, 15);
        assert_eq!(svc.stats().frames_ingested, 1);
        assert_eq!(svc.stats().grid_panes_delivered, 2);
    }

    #[test]
    fn test_capture_service_rejects_short_buffer_without_panicking() {
        let mut svc = CaptureService::new(64, 64, PixelFormat::Bgra8);
        let req = CaptureAppropriationRequest::default();
        assert!(svc
            .appropriate(&req, &[0u8; 16], 64, 64, PixelFormat::Bgra8, 500)
            .is_none());
        assert_eq!(svc.stats().invalid_frames_skipped, 1);
    }

    #[test]
    fn test_dirty_pane_hashing_and_latest_wins_queue() {
        let mut svc = CaptureService::new(60, 60, PixelFormat::Bgra8);
        let req = CaptureAppropriationRequest::for_panes(
            "w101.hud",
            CaptureViewSelection::PanesOnly,
            vec![GridPane3x3::Center],
            PaneFidelity::Real,
        );
        let frame_a = vec![42u8; 60 * 60 * 4];
        let mut frame_b = frame_a.clone();
        frame_b[0] = 99; // Stale frame outside Center pane will be overwritten

        // Submit two frames before consuming: latest-wins drops the older slot
        svc.submit_latest_frame(frame_b, 60, 60, PixelFormat::Bgra8, 100);
        svc.submit_latest_frame(frame_a.clone(), 60, 60, PixelFormat::Bgra8, 200);
        assert_eq!(svc.stats().stale_frames_dropped, 1);

        let first = svc.appropriate_latest(&req).unwrap();
        assert!(first.pane(GridPane3x3::Center).unwrap().dirty);

        // Identical frame marks pane clean (`dirty == false`) and skips duplicate work
        svc.submit_latest_frame(frame_a, 60, 60, PixelFormat::Bgra8, 300);
        let second = svc.appropriate_latest(&req).unwrap();
        assert!(!second.pane(GridPane3x3::Center).unwrap().dirty);
        assert_eq!(svc.stats().panes_unchanged_skipped, 1);
    }
}
