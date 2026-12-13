#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `capture_clock`: puts a capture source's timestamps on the host's clock, so every reading
//! is stamped when its frame was captured ("stamped at birth"), not when the host got round to
//! processing it.
//!
//! Why: a capture source has its own clock. Windows.Graphics.Capture stamps frames with DWM
//! `SystemRelativeTime` (milliseconds since boot), while the host's monotonic clock counts
//! from runner start. Mixing the two in one `captured_ms` field makes freshness checks and
//! watermarks compare unrelated numbers, and stamping readings with the tick time instead
//! makes old frames look fresh, which a look loop then over-corrects for.
//!
//! How: every frame is seen twice, stamped by the source (`source_ms`) and by the host on
//! arrival (`received_host_ms`). `received - source` is the clock offset plus that frame's
//! delivery delay. Delays vary but never go below the true minimum, so the smallest
//! difference in a recent window is the best offset estimate (the same minimum-delay filter
//! NTP uses). The host-clock capture time is `source_ms + offset`; it can be late by at most
//! the smallest delivery delay seen, typically under one compositor frame, and is never later
//! than arrival.
//!
//! If the source clock jumps (capturer restart, sleep and resume), the window is discarded.
//! Arithmetic only; no clock is read here (the caller passes both stamps).

use alloc::collections::VecDeque;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.sense.capture-clock",
        inputs: &["source-timestamp", "arrival-timestamp"],
        outputs: &["host-capture-timestamp", "delivery-latency"],
        subscribes: &[],
        publishes: &[DataTopic::Context],
    }],
    calls: &[],
};

/// Frames kept for the minimum-delay estimate: about 4 s at 60 fps, long enough to catch a
/// quick delivery among slow ones, short enough to follow slow clock drift.
const WINDOW: usize = 256;
/// A jump in `received - source` larger than this (ms) means the source clock was reset, not
/// that one frame was slow; a whole second of delivery delay is not a live frame.
const RESET_JUMP_MS: i64 = 1_000;

/// One frame's stamps on the host clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostCapture {
    /// Estimated capture time on the host clock, ms. Never after `received_host_ms`.
    pub captured_host_ms: u64,
    /// How long this frame took to arrive beyond the fastest recent frame, ms.
    pub delivery_ms: u64,
}

/// Maps one capture source's clock to the host clock.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureClock {
    /// `received_host_ms - source_ms` for recent frames, oldest first.
    diffs: VecDeque<i64>,
    last_source_ms: Option<u64>,
}

impl CaptureClock {
    /// An empty mapper.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the window (capturer replaced or target switched).
    pub fn reset(&mut self) {
        self.diffs.clear();
        self.last_source_ms = None;
    }

    /// Records a frame and returns its capture time on the host clock. `None` when the source
    /// gave no timestamp (`source_ms == 0`): the caller must then treat the capture time as
    /// unknown, not substitute the arrival time silently.
    pub fn observe(&mut self, source_ms: u64, received_host_ms: u64) -> Option<HostCapture> {
        if source_ms == 0 {
            return None;
        }
        // Both clocks are far below i64::MAX ms (292 million years), so these casts are exact.
        let diff = received_host_ms as i64 - source_ms as i64;
        let went_back = self.last_source_ms.is_some_and(|last| source_ms < last);
        let jumped = self
            .diffs
            .iter()
            .copied()
            .min()
            .is_some_and(|min| (diff - min).abs() > RESET_JUMP_MS);
        if went_back || jumped {
            self.diffs.clear();
        }
        self.last_source_ms = Some(source_ms);
        if self.diffs.len() >= WINDOW {
            self.diffs.pop_front();
        }
        self.diffs.push_back(diff);
        // A value was pushed just above, so the fallback is never taken.
        let offset = self.diffs.iter().copied().min().unwrap_or(diff);
        let captured = (source_ms as i64 + offset).clamp(0, received_host_ms as i64) as u64;
        Some(HostCapture {
            captured_host_ms: captured,
            delivery_ms: received_host_ms - captured,
        })
    }
}
