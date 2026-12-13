//! `pane_subscription`: High-throughput, zero-copy spatial pane subscription broker.
//!
//! Allows autonomous vision services (OCR, combat detectors, radar observers) to subscribe
//! strictly to the 3x3 screen panes they require, at custom cadences (0.1–60 Hz), in either
//! REAL or REDUCED fidelity, preventing full-frame buffer reallocations.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.capture.pane-broker",
        inputs: &["raw-frame", "subscriptions"],
        outputs: &["pane-slices"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::{GridPane3x3, ViewFidelity};
use std::collections::HashMap;
use uuid::Uuid;

/// Pixel format of the underlying capture stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Bgra8,
    Rgba8,
    Rgb8,
}

impl PixelFormat {
    pub const fn bytes_per_pixel(&self) -> usize {
        match self {
            PixelFormat::Bgra8 | PixelFormat::Rgba8 => 4,
            PixelFormat::Rgb8 => 3,
        }
    }
}

/// Represents an incoming full video frame from the capture surface.
#[derive(Debug, Clone)]
pub struct RawCaptureFrame {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub buffer: Vec<u8>,
}

impl RawCaptureFrame {
    pub fn new(
        sequence: u64,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        buffer: Vec<u8>,
    ) -> Self {
        Self {
            sequence,
            timestamp_us,
            width,
            height,
            format,
            buffer,
        }
    }
}

/// A borrowed, zero-copy scanline window into a specific spatial sub-pane.
#[derive(Debug)]
pub struct PaneSlice<'a> {
    pub pane: GridPane3x3,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub parent_width: u32,
    pub format: PixelFormat,
    pub parent_buffer: &'a [u8],
}

impl<'a> PaneSlice<'a> {
    /// Copies scanlines out into a contiguous owned sub-image buffer.
    pub fn to_contiguous_buffer(&self) -> Vec<u8> {
        let bpp = self.format.bytes_per_pixel();
        let row_bytes = self.width as usize * bpp;
        let parent_stride = self.parent_width as usize * bpp;
        let mut out = Vec::with_capacity(row_bytes * self.height as usize);

        for row in 0..self.height {
            let offset = ((self.y + row) as usize * parent_stride) + (self.x as usize * bpp);
            let row_slice = &self.parent_buffer[offset..offset + row_bytes];
            out.extend_from_slice(row_slice);
        }
        out
    }

    /// Fast nearest-neighbor 2x downsampler for REDUCED analysis buffers.
    pub fn downsample_2x(&self) -> (u32, u32, Vec<u8>) {
        let bpp = self.format.bytes_per_pixel();
        let target_w = (self.width / 2).max(1);
        let target_h = (self.height / 2).max(1);
        let parent_stride = self.parent_width as usize * bpp;
        let mut out = Vec::with_capacity(target_w as usize * target_h as usize * bpp);

        for dy in 0..target_h {
            let sy = self.y + (dy * 2);
            let row_offset = (sy as usize * parent_stride) + (self.x as usize * bpp);
            for dx in 0..target_w {
                let sx = dx * 2;
                let pixel_offset = row_offset + (sx as usize * bpp);
                out.extend_from_slice(&self.parent_buffer[pixel_offset..pixel_offset + bpp]);
            }
        }
        (target_w, target_h, out)
    }
}

/// A service's registered pane subscription configuration.
#[derive(Debug, Clone)]
pub struct PaneSubscription {
    pub id: Uuid,
    pub name: String,
    pub target_panes: Vec<GridPane3x3>,
    pub target_hz: f32,
    pub fidelity: ViewFidelity,
    pub last_delivery_us: u64,
}

impl PaneSubscription {
    pub fn new(
        name: impl Into<String>,
        target_panes: Vec<GridPane3x3>,
        target_hz: f32,
        fidelity: ViewFidelity,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            target_panes,
            target_hz: target_hz.clamp(0.1, 60.0),
            fidelity,
            last_delivery_us: 0,
        }
    }

    /// Determines if this subscriber is due for a new frame based on elapsed time.
    pub fn is_due(&self, current_us: u64) -> bool {
        if self.last_delivery_us == 0 {
            return true;
        }
        let interval_us = (1_000_000.0 / self.target_hz) as u64;
        current_us.saturating_sub(self.last_delivery_us) >= interval_us
    }
}

/// Delivery envelope sent to subscribers.
#[derive(Debug)]
pub struct PaneDelivery {
    pub subscriber_id: Uuid,
    pub sequence: u64,
    pub timestamp_us: u64,
    pub pane: GridPane3x3,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Performance and traffic metrics for the subscription broker.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrokerMetrics {
    pub frames_published: u64,
    pub deliveries_made: u64,
    pub evaluations_skipped: u64,
}

/// High-throughput broker coordinating pane subscriptions and zero-copy slice delivery.
pub struct PaneSubscriptionBroker {
    subscriptions: HashMap<Uuid, PaneSubscription>,
    metrics: BrokerMetrics,
}

impl Default for PaneSubscriptionBroker {
    fn default() -> Self {
        Self::new()
    }
}

impl PaneSubscriptionBroker {
    pub fn new() -> Self {
        Self {
            subscriptions: HashMap::new(),
            metrics: BrokerMetrics::default(),
        }
    }

    /// Registers a new subscriber, returning its unique handle.
    pub fn subscribe(&mut self, sub: PaneSubscription) -> Uuid {
        let id = sub.id;
        self.subscriptions.insert(id, sub);
        id
    }

    /// Unregisters an existing subscriber.
    pub fn unsubscribe(&mut self, id: Uuid) -> Option<PaneSubscription> {
        self.subscriptions.remove(&id)
    }

    pub fn subscription_count(&self) -> usize {
        self.subscriptions.len()
    }

    pub fn metrics(&self) -> BrokerMetrics {
        self.metrics
    }

    /// Dispatches an incoming frame to all active subscribers whose cadence interval is due.
    /// Returns deliveries partitioned by subscriber.
    pub fn dispatch_frame(&mut self, frame: &RawCaptureFrame) -> Vec<PaneDelivery> {
        self.dispatch_raw(
            frame.sequence,
            frame.timestamp_us,
            frame.width,
            frame.height,
            frame.format,
            &frame.buffer,
        )
    }

    /// Dispatches a raw pixel slice directly to active subscribers without requiring an owned RawCaptureFrame.
    pub fn dispatch_raw(
        &mut self,
        sequence: u64,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        buffer: &[u8],
    ) -> Vec<PaneDelivery> {
        self.metrics.frames_published += 1;
        let mut deliveries = Vec::new();

        if self.subscriptions.is_empty() {
            self.metrics.evaluations_skipped += 1;
            return deliveries;
        }

        let current_us = timestamp_us;

        for sub in self.subscriptions.values_mut() {
            if !sub.is_due(current_us) {
                continue;
            }

            sub.last_delivery_us = current_us;

            for &pane in &sub.target_panes {
                let norm_bounds = pane.normalized_bounds();
                let (px, py, pw, ph) = norm_bounds.to_pixel_rect(width, height);

                let slice = PaneSlice {
                    pane,
                    x: px,
                    y: py,
                    width: pw,
                    height: ph,
                    parent_width: width,
                    format,
                    parent_buffer: buffer,
                };

                let (final_w, final_h, final_data) = match sub.fidelity {
                    ViewFidelity::Real { .. } => (pw, ph, slice.to_contiguous_buffer()),
                    ViewFidelity::Reduced { .. } => {
                        let (rw, rh, rdata) = slice.downsample_2x();
                        (rw, rh, rdata)
                    }
                };

                deliveries.push(PaneDelivery {
                    subscriber_id: sub.id,
                    sequence,
                    timestamp_us,
                    pane,
                    width: final_w,
                    height: final_h,
                    data: final_data,
                });
                self.metrics.deliveries_made += 1;
            }
        }

        deliveries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_mock_frame(seq: u64, timestamp_us: u64, width: u32, height: u32) -> RawCaptureFrame {
        let bpp = PixelFormat::Bgra8.bytes_per_pixel();
        let mut buffer = vec![0u8; (width * height) as usize * bpp];
        // Seed unique bytes so extraction can be verified
        for (i, byte) in buffer.iter_mut().enumerate() {
            *byte = (i % 256) as u8;
        }
        RawCaptureFrame::new(seq, timestamp_us, width, height, PixelFormat::Bgra8, buffer)
    }

    #[test]
    fn test_subscription_cadence_rate_limiting() {
        let mut broker = PaneSubscriptionBroker::new();

        // 2 Hz subscriber (wants frames every 500ms / 500,000 us)
        let sub = PaneSubscription::new(
            "SlowOCR",
            vec![GridPane3x3::TopRight],
            2.0,
            ViewFidelity::Real {
                width: 300,
                height: 300,
            },
        );
        let sub_id = broker.subscribe(sub);

        // Simulate 60 FPS incoming stream (every ~16.6ms / 16,666 us) over 1 second (60 frames)
        let mut total_deliveries = 0;
        for frame_idx in 0..60 {
            let timestamp_us = frame_idx * 16_666;
            let frame = create_mock_frame(frame_idx, timestamp_us, 900, 900);
            let deliveries = broker.dispatch_frame(&frame);
            if !deliveries.is_empty() {
                assert_eq!(deliveries[0].subscriber_id, sub_id);
                assert_eq!(deliveries[0].pane, GridPane3x3::TopRight);
                total_deliveries += deliveries.len();
            }
        }

        // At 2 Hz over 1 second, should have delivered exactly 2 or 3 frames, not 60!
        assert!(
            total_deliveries == 2 || total_deliveries == 3,
            "Actual deliveries: {}",
            total_deliveries
        );
        assert_eq!(broker.metrics().frames_published, 60);
    }

    #[test]
    fn test_zero_copy_pane_slice_and_downsample() {
        let frame = create_mock_frame(1, 1000, 900, 900);
        let norm_bounds = GridPane3x3::BottomCenter.normalized_bounds();
        let (px, py, pw, ph) = norm_bounds.to_pixel_rect(frame.width, frame.height);

        let slice = PaneSlice {
            pane: GridPane3x3::BottomCenter,
            x: px,
            y: py,
            width: pw,
            height: ph,
            parent_width: frame.width,
            format: frame.format,
            parent_buffer: &frame.buffer,
        };

        // Real contiguous extraction
        let real_buffer = slice.to_contiguous_buffer();
        let expected_bytes = (pw * ph * 4) as usize;
        assert_eq!(real_buffer.len(), expected_bytes);

        // 2x Downsampled extraction
        let (dw, dh, downsampled) = slice.downsample_2x();
        assert_eq!(dw, pw / 2);
        assert_eq!(dh, ph / 2);
        assert_eq!(downsampled.len(), (dw * dh * 4) as usize);
    }

    #[test]
    fn test_empty_broker_skips_evaluations() {
        let mut broker = PaneSubscriptionBroker::new();
        let frame = create_mock_frame(1, 1000, 300, 300);
        let deliveries = broker.dispatch_frame(&frame);

        assert!(deliveries.is_empty());
        assert_eq!(broker.metrics().evaluations_skipped, 1);
        assert_eq!(broker.metrics().deliveries_made, 0);
    }
}
