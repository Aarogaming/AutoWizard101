#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `loaned_frame_pool`: `iceoryx2`/Cerulion-inspired in-process zero-clone frame slot pool
//! (`PROP-M2M-BUS-01`, `PROP-RUST-ECOSYSTEM-01`).
//!
//! Pre-allocates a fixed ring of reusable BGRA/luma frame buffers at startup. Producers write a
//! captured frame into a loaned slot once and hand out lightweight `Arc<LoanedFrame>` handles to
//! `DeltaVision`, `ZNCC`, `WinRT-OCR`, and `ShadowObserver` with `0` per-tick `Vec::clone()`
//! allocations once steady-state slots are recycled.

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

/// Fixed-capacity in-process zero-clone frame pool.
pub struct LoanedFramePool {
    slot_capacity: usize,
    max_slots: usize,
    free_slots: Vec<Vec<u8>>,
    next_seq: u64,
    allocations: u64,
    reuses: u64,
}

impl LoanedFramePool {
    /// Pre-allocates `max_slots` reusable frame buffers of `slot_capacity` bytes each.
    #[must_use]
    pub fn new(max_slots: usize, slot_capacity: usize) -> Self {
        let slots = max_slots.clamp(2, 32);
        let cap = slot_capacity.max(64);
        let mut free_slots = Vec::with_capacity(slots);
        for _ in 0..slots {
            free_slots.push(Vec::with_capacity(cap));
        }
        Self {
            slot_capacity: cap,
            max_slots: slots,
            free_slots,
            next_seq: 0,
            allocations: slots as u64,
            reuses: 0,
        }
    }

    /// Writes `payload` once into a recycled slot (zero allocation when a free slot is available)
    /// and returns a shared zero-copy `Arc<LoanedFrame>` for multiple concurrent readers.
    pub fn publish_frame(&mut self, width: u32, height: u32, payload: &[u8]) -> Arc<LoanedFrame> {
        let mut buf = if let Some(mut recycled) = self.free_slots.pop() {
            recycled.clear();
            self.reuses = self.reuses.saturating_add(1);
            recycled
        } else {
            self.allocations = self.allocations.saturating_add(1);
            Vec::with_capacity(self.slot_capacity.max(payload.len()))
        };
        buf.extend_from_slice(payload);
        self.next_seq = self.next_seq.saturating_add(1);
        Arc::new(LoanedFrame {
            frame_seq: self.next_seq,
            width,
            height,
            bytes: buf,
        })
    }

    /// Reclaims the underlying buffer into the free pool iff `frame` has no other live readers.
    /// Returns `true` when recycled with zero deallocation.
    pub fn try_recycle(&mut self, frame: Arc<LoanedFrame>) -> bool {
        if self.free_slots.len() >= self.max_slots {
            return false;
        }
        match Arc::try_unwrap(frame) {
            Ok(inner) => {
                self.free_slots.push(inner.bytes);
                true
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaned_frame_pool_shares_zero_copy_across_readers_and_recycles_without_realloc() {
        let mut pool = LoanedFramePool::new(3, 1024);
        assert_eq!(pool.allocation_count(), 3);

        let f1 = pool.publish_frame(16, 16, &[0xAB; 256]);
        let reader_a = Arc::clone(&f1);
        let reader_b = Arc::clone(&f1);
        assert_eq!(reader_a.bytes.as_ptr(), reader_b.bytes.as_ptr());

        // Cannot recycle while reader_a / reader_b still hold references.
        assert!(!pool.try_recycle(f1));
        drop(reader_a);
        // Last reader releases and recycles cleanly.
        assert!(pool.try_recycle(reader_b));

        // Next publish reuses the recycled slot with 0 new heap allocations.
        let allocs_before = pool.allocation_count();
        let f2 = pool.publish_frame(16, 16, &[0xCD; 256]);
        assert_eq!(f2.frame_seq, 2);
        assert_eq!(pool.allocation_count(), allocs_before);
        assert!(pool.reuse_count() >= 2);
    }
}
