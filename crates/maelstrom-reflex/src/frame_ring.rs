//! `frame_ring`: Pre-allocated circular frame buffer for zero-allocation capture pipelines.
//!
//! Provides a fixed-capacity ring buffer of pre-allocated frame slots to avoid heap churn
//! during high-FPS screen capture (DXGI / WGC / BitBlt). Integrates directly with
//! `PaneSubscriptionBroker`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.capture.frame-ring",
        inputs: &["frames"],
        outputs: &["frame-slots"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::pane_subscription::{PaneDelivery, PaneSubscriptionBroker, PixelFormat};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

/// Configuration for pre-allocated frame memory in the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRingConfig {
    pub slot_count: usize,
    pub max_width: u32,
    pub max_height: u32,
    pub format: PixelFormat,
}

impl FrameRingConfig {
    pub fn new(slot_count: usize, max_width: u32, max_height: u32, format: PixelFormat) -> Self {
        Self {
            slot_count: slot_count.max(2),
            max_width,
            max_height,
            format,
        }
    }

    /// Default 1080p BGRA config with 4 frame slots (~33.1 MB total pre-allocation).
    pub fn standard_1080p() -> Self {
        Self::new(4, 1920, 1080, PixelFormat::Bgra8)
    }

    /// Compact 720p config with 4 frame slots (~14.7 MB total pre-allocation).
    pub fn compact_720p() -> Self {
        Self::new(4, 1280, 720, PixelFormat::Bgra8)
    }

    /// Byte capacity required for a single slot at max dimensions.
    pub fn slot_byte_capacity(&self) -> usize {
        (self.max_width as usize) * (self.max_height as usize) * self.format.bytes_per_pixel()
    }

    /// Total byte capacity pre-allocated across all slots.
    pub fn total_byte_capacity(&self) -> usize {
        self.slot_byte_capacity() * self.slot_count
    }
}

/// Errors that can occur during ring buffer operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameRingError {
    CapacityExceeded {
        required: usize,
        capacity: usize,
    },
    SourceTooSmall {
        provided: usize,
        expected: usize,
    },
    InvalidDimensions {
        width: u32,
        height: u32,
    },
    RingEmpty,
    SequenceEvicted {
        requested: u64,
        oldest_available: u64,
    },
    FutureSequence {
        requested: u64,
        latest_available: u64,
    },
    LockPoisoned,
}

impl std::fmt::Display for FrameRingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CapacityExceeded { required, capacity } => {
                write!(
                    f,
                    "Frame requires {} bytes, exceeding slot capacity of {}",
                    required, capacity
                )
            }
            Self::SourceTooSmall { provided, expected } => {
                write!(
                    f,
                    "Source buffer has {} bytes, expected at least {}",
                    provided, expected
                )
            }
            Self::InvalidDimensions { width, height } => {
                write!(
                    f,
                    "Invalid frame dimensions: {}x{} (must be > 0)",
                    width, height
                )
            }
            Self::RingEmpty => write!(f, "Frame ring buffer is empty"),
            Self::SequenceEvicted {
                requested,
                oldest_available,
            } => {
                write!(
                    f,
                    "Sequence {} has been evicted (oldest available: {})",
                    requested, oldest_available
                )
            }
            Self::FutureSequence {
                requested,
                latest_available,
            } => {
                write!(
                    f,
                    "Sequence {} has not been written yet (latest available: {})",
                    requested, latest_available
                )
            }
            Self::LockPoisoned => write!(f, "Frame slot lock poisoned"),
        }
    }
}

impl std::error::Error for FrameRingError {}

/// A single pre-allocated slot holding frame metadata and raw pixel bytes.
#[derive(Debug)]
pub struct FrameSlot {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub valid_len: usize,
    buffer: Vec<u8>,
}

impl FrameSlot {
    pub fn new(byte_capacity: usize, format: PixelFormat) -> Self {
        Self {
            sequence: 0,
            timestamp_us: 0,
            width: 0,
            height: 0,
            format,
            valid_len: 0,
            buffer: vec![0u8; byte_capacity],
        }
    }

    #[inline]
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    #[inline]
    pub fn timestamp_us(&self) -> u64 {
        self.timestamp_us
    }

    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub fn format(&self) -> PixelFormat {
        self.format
    }

    #[inline]
    pub fn valid_len(&self) -> usize {
        self.valid_len
    }

    #[inline]
    pub fn byte_capacity(&self) -> usize {
        self.buffer.len()
    }

    /// Access the valid pixel slice of this slot.
    #[inline]
    pub fn pixel_data(&self) -> &[u8] {
        &self.buffer[..self.valid_len]
    }

    /// hot_path
    ///
    /// Copies pixel bytes into this slot without re-allocating.
    pub fn write_pixels(
        &mut self,
        sequence: u64,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        source: &[u8],
    ) -> Result<(), FrameRingError> {
        if width == 0 || height == 0 {
            return Err(FrameRingError::InvalidDimensions { width, height });
        }
        let required = (width as usize) * (height as usize) * format.bytes_per_pixel();
        if source.len() < required {
            return Err(FrameRingError::SourceTooSmall {
                provided: source.len(),
                expected: required,
            });
        }
        if required > self.buffer.len() {
            return Err(FrameRingError::CapacityExceeded {
                required,
                capacity: self.buffer.len(),
            });
        }

        self.buffer[..required].copy_from_slice(&source[..required]);
        self.sequence = sequence;
        self.timestamp_us = timestamp_us;
        self.width = width;
        self.height = height;
        self.format = format;
        self.valid_len = required;
        Ok(())
    }

    /// Writes directly into the pre-allocated buffer using a custom writer closure.
    pub fn write_with<F>(
        &mut self,
        sequence: u64,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        writer: F,
    ) -> Result<(), FrameRingError>
    where
        F: FnOnce(&mut [u8]) -> Result<usize, FrameRingError>,
    {
        if width == 0 || height == 0 {
            return Err(FrameRingError::InvalidDimensions { width, height });
        }
        let required = (width as usize) * (height as usize) * format.bytes_per_pixel();
        if required > self.buffer.len() {
            return Err(FrameRingError::CapacityExceeded {
                required,
                capacity: self.buffer.len(),
            });
        }

        let bytes_written = writer(&mut self.buffer[..required])?;
        if bytes_written < required {
            return Err(FrameRingError::SourceTooSmall {
                provided: bytes_written,
                expected: required,
            });
        }

        self.sequence = sequence;
        self.timestamp_us = timestamp_us;
        self.width = width;
        self.height = height;
        self.format = format;
        self.valid_len = required;
        Ok(())
    }
}

/// Pre-allocated, zero-allocation circular buffer of frame slots.
pub struct SpatialFrameRing {
    config: FrameRingConfig,
    slots: Vec<RwLock<FrameSlot>>,
    total_written: AtomicU64,
}

impl SpatialFrameRing {
    /// Creates a new ring buffer with pre-allocated slots based on the configuration.
    pub fn new(config: FrameRingConfig) -> Self {
        let cap = config.slot_byte_capacity();
        let mut slots = Vec::with_capacity(config.slot_count);
        for _ in 0..config.slot_count {
            slots.push(RwLock::new(FrameSlot::new(cap, config.format)));
        }
        Self {
            config,
            slots,
            total_written: AtomicU64::new(0),
        }
    }

    #[inline]
    pub fn config(&self) -> &FrameRingConfig {
        &self.config
    }

    #[inline]
    pub fn slot_count(&self) -> usize {
        self.config.slot_count
    }

    #[inline]
    pub fn total_written(&self) -> u64 {
        self.total_written.load(Ordering::SeqCst)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.total_written() == 0
    }

    #[inline]
    pub fn latest_sequence(&self) -> Option<u64> {
        let total = self.total_written();
        if total == 0 {
            None
        } else {
            Some(total - 1)
        }
    }

    #[inline]
    pub fn oldest_available_sequence(&self) -> Option<u64> {
        let total = self.total_written();
        if total == 0 {
            None
        } else {
            Some(total.saturating_sub(self.config.slot_count as u64))
        }
    }

    /// Pushes a new frame into the next slot, overwriting the oldest slot if full.
    /// Acquires the target slot's `RwLock` and delegates the zero-allocation copy to
    /// `FrameSlot::write_pixels` (`/// hot_path`). Lock-free 60 Hz transport uses `kinetic_bus`.
    /// Returns the sequence number assigned to the frame.
    pub fn push_frame(
        &self,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        data: &[u8],
    ) -> Result<u64, FrameRingError> {
        if width > self.config.max_width || height > self.config.max_height {
            let req = (width as usize) * (height as usize) * format.bytes_per_pixel();
            return Err(FrameRingError::CapacityExceeded {
                required: req,
                capacity: self.config.slot_byte_capacity(),
            });
        }

        let seq = self.total_written.fetch_add(1, Ordering::SeqCst);
        let slot_idx = (seq as usize) % self.config.slot_count;
        let mut slot = self.slots[slot_idx]
            .write()
            .map_err(|_| FrameRingError::LockPoisoned)?;

        slot.write_pixels(seq, timestamp_us, width, height, format, data)?;
        Ok(seq)
    }

    /// Pushes a new frame using a custom zero-copy writer closure.
    pub fn push_frame_with<F>(
        &self,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        writer: F,
    ) -> Result<u64, FrameRingError>
    where
        F: FnOnce(&mut [u8]) -> Result<usize, FrameRingError>,
    {
        if width > self.config.max_width || height > self.config.max_height {
            let req = (width as usize) * (height as usize) * format.bytes_per_pixel();
            return Err(FrameRingError::CapacityExceeded {
                required: req,
                capacity: self.config.slot_byte_capacity(),
            });
        }

        let seq = self.total_written.fetch_add(1, Ordering::SeqCst);
        let slot_idx = (seq as usize) % self.config.slot_count;
        let mut slot = self.slots[slot_idx]
            .write()
            .map_err(|_| FrameRingError::LockPoisoned)?;

        slot.write_with(seq, timestamp_us, width, height, format, writer)?;
        Ok(seq)
    }

    /// Reads the latest frame in the ring through a closure while holding the slot's read `RwLock`.
    pub fn read_latest<R>(&self, f: impl FnOnce(&FrameSlot) -> R) -> Result<R, FrameRingError> {
        let latest_seq = self.latest_sequence().ok_or(FrameRingError::RingEmpty)?;
        let slot_idx = (latest_seq as usize) % self.config.slot_count;
        let slot = self.slots[slot_idx]
            .read()
            .map_err(|_| FrameRingError::LockPoisoned)?;

        if slot.sequence != latest_seq {
            return Err(FrameRingError::SequenceEvicted {
                requested: latest_seq,
                oldest_available: slot.sequence,
            });
        }

        Ok(f(&slot))
    }

    /// Reads a specific frame sequence from the ring if it hasn't been evicted.
    pub fn read_by_sequence<R>(
        &self,
        sequence: u64,
        f: impl FnOnce(&FrameSlot) -> R,
    ) -> Result<R, FrameRingError> {
        let total = self.total_written();
        if total == 0 {
            return Err(FrameRingError::RingEmpty);
        }
        if sequence >= total {
            return Err(FrameRingError::FutureSequence {
                requested: sequence,
                latest_available: total - 1,
            });
        }
        let oldest = total.saturating_sub(self.config.slot_count as u64);
        if sequence < oldest {
            return Err(FrameRingError::SequenceEvicted {
                requested: sequence,
                oldest_available: oldest,
            });
        }

        let slot_idx = (sequence as usize) % self.config.slot_count;
        let slot = self.slots[slot_idx]
            .read()
            .map_err(|_| FrameRingError::LockPoisoned)?;

        if slot.sequence != sequence {
            return Err(FrameRingError::SequenceEvicted {
                requested: sequence,
                oldest_available: slot.sequence,
            });
        }

        Ok(f(&slot))
    }

    /// Dispatches the latest frame in the ring directly to the pane subscription broker
    /// without any full-frame heap allocations.
    pub fn dispatch_latest_to_broker(
        &self,
        broker: &mut PaneSubscriptionBroker,
    ) -> Result<Vec<PaneDelivery>, FrameRingError> {
        self.read_latest(|slot| {
            broker.dispatch_raw(
                slot.sequence,
                slot.timestamp_us,
                slot.width,
                slot.height,
                slot.format,
                slot.pixel_data(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane_subscription::PaneSubscription;
    use maelstrom_core::{GridPane3x3, ViewFidelity};

    fn create_test_frame_data(width: u32, height: u32, seed: u8) -> Vec<u8> {
        let len = (width * height * 4) as usize;
        let mut buf = vec![0u8; len];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((i as u8).wrapping_add(seed)) % 255;
        }
        buf
    }

    #[test]
    fn test_frame_ring_initialization_and_preallocation() {
        let config = FrameRingConfig::new(4, 640, 480, PixelFormat::Bgra8);
        let ring = SpatialFrameRing::new(config);

        assert_eq!(ring.slot_count(), 4);
        assert_eq!(ring.total_written(), 0);
        assert!(ring.is_empty());
        assert_eq!(ring.latest_sequence(), None);
        assert_eq!(ring.oldest_available_sequence(), None);

        let slot_cap = 640 * 480 * 4;
        assert_eq!(config.slot_byte_capacity(), slot_cap);
        assert_eq!(config.total_byte_capacity(), slot_cap * 4);
    }

    #[test]
    fn test_push_and_read_latest() {
        let config = FrameRingConfig::new(3, 100, 100, PixelFormat::Bgra8);
        let ring = SpatialFrameRing::new(config);

        let data1 = create_test_frame_data(100, 100, 1);
        let seq1 = ring
            .push_frame(1000, 100, 100, PixelFormat::Bgra8, &data1)
            .unwrap();
        assert_eq!(seq1, 0);
        assert_eq!(ring.total_written(), 1);
        assert!(!ring.is_empty());

        let read_result = ring.read_latest(|slot| {
            assert_eq!(slot.sequence, 0);
            assert_eq!(slot.timestamp_us, 1000);
            assert_eq!(slot.width, 100);
            assert_eq!(slot.height, 100);
            assert_eq!(slot.pixel_data(), &data1[..]);
            true
        });
        assert_eq!(read_result, Ok(true));
    }

    #[test]
    fn test_circular_overwrite_and_eviction() {
        let config = FrameRingConfig::new(3, 10, 10, PixelFormat::Bgra8);
        let ring = SpatialFrameRing::new(config);

        // Push 6 frames (0, 1, 2, 3, 4, 5) into a 3-slot ring
        for i in 0..6 {
            let data = create_test_frame_data(10, 10, i as u8);
            let seq = ring
                .push_frame(i * 100, 10, 10, PixelFormat::Bgra8, &data)
                .unwrap();
            assert_eq!(seq, i);
        }

        assert_eq!(ring.total_written(), 6);
        assert_eq!(ring.latest_sequence(), Some(5));
        assert_eq!(ring.oldest_available_sequence(), Some(3));

        // Latest frame (seq 5) should be readable
        let read_latest = ring.read_latest(|slot| slot.sequence).unwrap();
        assert_eq!(read_latest, 5);

        // Active slots (seq 3, 4, 5) should be readable by sequence
        assert_eq!(ring.read_by_sequence(3, |s| s.sequence).unwrap(), 3);
        assert_eq!(ring.read_by_sequence(4, |s| s.sequence).unwrap(), 4);
        assert_eq!(ring.read_by_sequence(5, |s| s.sequence).unwrap(), 5);

        // Evicted slot (seq 0, 1, 2) should fail with SequenceEvicted
        assert_eq!(
            ring.read_by_sequence(1, |_| ()),
            Err(FrameRingError::SequenceEvicted {
                requested: 1,
                oldest_available: 3
            })
        );

        // Future sequence should fail with FutureSequence
        assert_eq!(
            ring.read_by_sequence(10, |_| ()),
            Err(FrameRingError::FutureSequence {
                requested: 10,
                latest_available: 5
            })
        );
    }

    #[test]
    fn test_push_frame_with_closure() {
        let config = FrameRingConfig::new(2, 20, 20, PixelFormat::Bgra8);
        let ring = SpatialFrameRing::new(config);

        let seq = ring
            .push_frame_with(5000, 20, 20, PixelFormat::Bgra8, |buf| {
                for (i, b) in buf.iter_mut().enumerate() {
                    *b = (i % 250) as u8;
                }
                Ok(buf.len())
            })
            .unwrap();

        assert_eq!(seq, 0);
        ring.read_latest(|slot| {
            assert_eq!(slot.sequence, 0);
            assert_eq!(slot.timestamp_us, 5000);
            assert_eq!(slot.valid_len, 20 * 20 * 4);
            assert_eq!(slot.pixel_data()[0], 0);
            assert_eq!(slot.pixel_data()[1], 1);
        })
        .unwrap();
    }

    #[test]
    fn test_dispatch_latest_to_broker_integration() {
        let config = FrameRingConfig::new(2, 90, 90, PixelFormat::Bgra8);
        let ring = SpatialFrameRing::new(config);
        let mut broker = PaneSubscriptionBroker::new();

        let sub_id = broker.subscribe(PaneSubscription::new(
            "CenterRadar",
            vec![GridPane3x3::Center, GridPane3x3::BottomCenter],
            30.0,
            ViewFidelity::Real {
                width: 90,
                height: 90,
            },
        ));

        let data = create_test_frame_data(90, 90, 42);
        ring.push_frame(100_000, 90, 90, PixelFormat::Bgra8, &data)
            .unwrap();

        let deliveries = ring.dispatch_latest_to_broker(&mut broker).unwrap();
        assert_eq!(deliveries.len(), 2);
        assert_eq!(deliveries[0].subscriber_id, sub_id);
        assert_eq!(deliveries[0].pane, GridPane3x3::Center);
        assert_eq!(deliveries[0].width, 30);
        assert_eq!(deliveries[0].height, 30);
        assert_eq!(deliveries[1].pane, GridPane3x3::BottomCenter);
        assert_eq!(deliveries[1].width, 30);
        assert_eq!(deliveries[1].height, 30);
    }

    #[test]
    fn test_error_handling() {
        let config = FrameRingConfig::new(2, 50, 50, PixelFormat::Bgra8);
        let ring = SpatialFrameRing::new(config);

        // Empty ring read
        assert_eq!(ring.read_latest(|_| ()), Err(FrameRingError::RingEmpty));

        // Capacity exceeded (dimensions larger than max configured)
        let too_large = vec![0u8; 100 * 100 * 4];
        assert_eq!(
            ring.push_frame(0, 100, 100, PixelFormat::Bgra8, &too_large),
            Err(FrameRingError::CapacityExceeded {
                required: 100 * 100 * 4,
                capacity: 50 * 50 * 4,
            })
        );

        // Source buffer too small
        let too_short = vec![0u8; 10];
        assert_eq!(
            ring.push_frame(0, 50, 50, PixelFormat::Bgra8, &too_short),
            Err(FrameRingError::SourceTooSmall {
                provided: 10,
                expected: 50 * 50 * 4,
            })
        );

        // Invalid zero dimensions
        assert_eq!(
            ring.push_frame(0, 0, 50, PixelFormat::Bgra8, &too_short),
            Err(FrameRingError::InvalidDimensions {
                width: 0,
                height: 50
            })
        );
    }
}
