#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `loaned_frame_pool`: `iceoryx2`/Cerulion-inspired in-process zero-clone frame slot pool
//! (`PROP-M2M-BUS-01`, `PROP-RUST-ECOSYSTEM-01`).
//!
//! Pre-allocates a fixed ring of reusable BGRA/luma frame buffers at startup. Producers write a
//! captured frame into a loaned slot once and hand out lightweight `Arc<LoanedFrame>` handles to
//! `DeltaVision`, `ZNCC`, `WinRT-OCR`, and `ShadowObserver` with `0` per-tick `Vec::clone()`
//! allocations once steady-state slots are recycled.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.frames.loaned-pool",
        inputs: &["frames"],
        outputs: &["loaned-slots"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use std::sync::Arc;

/// Immutable published frame shared across zero-copy perception readers.
#[derive(Debug, Clone)]
pub struct LoanedFrame {
    /// Monotonic frame sequence number.
    pub frame_seq: u64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Tightly packed pixel payload (`bytes.len() <= slot_capacity`).
    pub bytes: Vec<u8>,
}

/// Explicit backpressure policy when all pre-allocated frame slots are held by slow readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackpressurePolicy {
    /// Fail-closed default: drop incoming frame when no free slot is available (`0` extra allocs).
    DropNewest,
    /// Allocate an overflow buffer (bounded only by caller discipline; for offline lossless capture).
    AllowOverflow,
}

/// Fixed-capacity in-process zero-clone frame pool with explicit backpressure bounds.
pub struct LoanedFramePool {
    slot_capacity: usize,
    max_slots: usize,
    policy: BackpressurePolicy,
    free_slots: Vec<Vec<u8>>,
    next_seq: u64,
    allocations: u64,
    reuses: u64,
    dropped_frames: u64,
    in_flight_bytes: usize,
    high_water_bytes: usize,
}

impl LoanedFramePool {
    /// Pre-allocates `max_slots` reusable frame buffers of `slot_capacity` bytes each using the
    /// fail-closed [`BackpressurePolicy::DropNewest`] default.
    #[must_use]
    pub fn new(max_slots: usize, slot_capacity: usize) -> Self {
        Self::with_policy(max_slots, slot_capacity, BackpressurePolicy::DropNewest)
    }

    /// Pre-allocates `max_slots` reusable frame buffers with an explicit [`BackpressurePolicy`].
    #[must_use]
    pub fn with_policy(max_slots: usize, slot_capacity: usize, policy: BackpressurePolicy) -> Self {
        let slots = max_slots.clamp(2, 32);
        let cap = slot_capacity.max(64);
        let mut free_slots = Vec::with_capacity(slots);
        for _ in 0..slots {
            free_slots.push(Vec::with_capacity(cap));
        }
        Self {
            slot_capacity: cap,
            max_slots: slots,
            policy,
            free_slots,
            next_seq: 0,
            allocations: slots as u64,
            reuses: 0,
            dropped_frames: 0,
            in_flight_bytes: 0,
            high_water_bytes: 0,
        }
    }

    /// Attempts to publish `payload` into a recycled slot. Under `DropNewest`, returns `None` and
    /// increments `dropped_frames` when all slots are held by slow readers (`0` extra allocations).
    pub fn try_publish_frame(
        &mut self,
        width: u32,
        height: u32,
        payload: &[u8],
    ) -> Option<Arc<LoanedFrame>> {
        let mut buf = if let Some(mut recycled) = self.free_slots.pop() {
            recycled.clear();
            self.reuses = self.reuses.saturating_add(1);
            recycled
        } else {
            match self.policy {
                BackpressurePolicy::DropNewest => {
                    self.dropped_frames = self.dropped_frames.saturating_add(1);
                    return None;
                }
                BackpressurePolicy::AllowOverflow => {
                    self.allocations = self.allocations.saturating_add(1);
                    Vec::with_capacity(self.slot_capacity.max(payload.len()))
                }
            }
        };
        buf.extend_from_slice(payload);
        self.in_flight_bytes = self.in_flight_bytes.saturating_add(buf.capacity());
        if self.in_flight_bytes > self.high_water_bytes {
            self.high_water_bytes = self.in_flight_bytes;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        Some(Arc::new(LoanedFrame {
            frame_seq: self.next_seq,
            width,
            height,
            bytes: buf,
        }))
    }

    /// Reclaims the underlying buffer into the free pool iff `frame` has no other live readers.
    /// Returns `true` when recycled with zero deallocation.
    pub fn try_recycle(&mut self, frame: Arc<LoanedFrame>) -> bool {
        match Arc::try_unwrap(frame) {
            Ok(inner) => {
                self.in_flight_bytes = self.in_flight_bytes.saturating_sub(inner.bytes.capacity());
                if self.free_slots.len() < self.max_slots {
                    self.free_slots.push(inner.bytes);
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        }
    }

    /// Total number of slot reuses (zero-alloc publishes).
    #[must_use]
    pub fn reuse_count(&self) -> u64 {
        self.reuses
    }

    /// Total heap buffer allocations performed since creation.
    #[must_use]
    pub fn allocation_count(&self) -> u64 {
        self.allocations
    }

    /// Total frames dropped under `BackpressurePolicy::DropNewest` when readers stalled.
    #[must_use]
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    /// Peak in-flight buffer capacity (bytes) observed across all publishes.
    #[must_use]
    pub fn high_water_bytes(&self) -> usize {
        self.high_water_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaned_frame_pool_shares_zero_copy_and_bounds_memory_under_stalled_readers() {
        let mut pool = LoanedFramePool::new(2, 1024);
        assert_eq!(pool.allocation_count(), 2);

        let f1 = pool
            .try_publish_frame(16, 16, &[0xAB; 256])
            .expect("slot 1");
        let reader_a = Arc::clone(&f1);
        let reader_b = Arc::clone(&f1);
        assert_eq!(reader_a.bytes.as_ptr(), reader_b.bytes.as_ptr());

        let f2 = pool
            .try_publish_frame(16, 16, &[0xCD; 256])
            .expect("slot 2");

        // Regression for AUDIT.md probe: 100 publishes with stalled readers must NOT allocate
        // 100 new buffers under default DropNewest backpressure.
        for _ in 0..100 {
            assert!(pool.try_publish_frame(16, 16, &[0xEF; 256]).is_none());
        }
        assert_eq!(pool.dropped_frames(), 100);
        assert_eq!(pool.allocation_count(), 2);
        assert_eq!(pool.high_water_bytes(), 2 * 1024);

        // Cannot recycle f1 while reader_a / reader_b still hold references.
        assert!(!pool.try_recycle(f1));
        drop(reader_a);
        assert!(pool.try_recycle(reader_b));
        assert!(pool.try_recycle(f2));

        // Recycling restores zero-alloc publishing.
        let f3 = pool
            .try_publish_frame(16, 16, &[0x11; 256])
            .expect("reused slot");
        assert_eq!(f3.frame_seq, 3);
        assert_eq!(pool.allocation_count(), 2);
    }
}
