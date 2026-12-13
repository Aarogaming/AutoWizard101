//! `kinetic_bus`: Lane 1 in-process zero-serialization bus (`rtrb` wait-free
//! ring buffer + `arc-swap` lock-free state snapshot) (`PROP-M2M-BUS-01`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.transport.kinetic-ring",
        inputs: &["tick-frames", "snapshot"],
        outputs: &["tick-frames", "snapshot"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::sync::Arc;

use arc_swap::ArcSwap;
use rtrb::{Consumer, Producer, RingBuffer};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KineticTickFrame {
    pub frame_seq: u64,
    pub timestamp_ms: u64,
    pub flow_magnitude: f32,
    pub primary_meter: f32,
    pub state_hash: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KineticStateSnapshot {
    pub lease_active: bool,
    pub drive_mode: String,
    pub active_card_id: String,
    pub last_frame_seq: u64,
}

impl Default for KineticStateSnapshot {
    fn default() -> Self {
        Self {
            lease_active: false,
            drive_mode: "Idle".into(),
            active_card_id: String::new(),
            last_frame_seq: 0,
        }
    }
}

pub fn create_kinetic_ring(
    capacity: usize,
) -> (Producer<KineticTickFrame>, Consumer<KineticTickFrame>) {
    RingBuffer::new(capacity)
}

pub struct SharedKineticSnapshot {
    inner: ArcSwap<KineticStateSnapshot>,
}

impl Default for SharedKineticSnapshot {
    fn default() -> Self {
        Self {
            inner: ArcSwap::from_pointee(KineticStateSnapshot::default()),
        }
    }
}

impl SharedKineticSnapshot {
    pub fn load(&self) -> Arc<KineticStateSnapshot> {
        self.inner.load_full()
    }

    pub fn store(&self, next: KineticStateSnapshot) {
        self.inner.store(Arc::new(next));
    }
}

use maelstrom_core::data_service::{Capability, CapabilityProvider};

/// Contract of `reflex.transport.kinetic-ring`: replay frames through a bounded ring.
pub struct ReplayKineticRing;

/// Ring capacity and the synthetic frames to push, in order.
pub struct KineticReplayRequest<'a> {
    /// Ring slots; frames beyond it are counted as dropped, never blocked on.
    pub capacity: usize,
    /// Frames offered to the producer end.
    pub frames: &'a [KineticTickFrame],
}

/// What the consumer end saw after the replay.
#[derive(Debug, Clone, PartialEq)]
pub struct KineticReplayOutcome {
    /// Frames drained in FIFO order.
    pub drained: Vec<KineticTickFrame>,
    /// Frames refused because the ring was full.
    pub dropped: usize,
    /// Snapshot stored from the last drained frame.
    pub snapshot: KineticStateSnapshot,
}

impl Capability for ReplayKineticRing {
    const ID: &'static str = "reflex.transport.kinetic-ring";
    type Request<'a> = KineticReplayRequest<'a>;
    type Response = KineticReplayOutcome;
}

/// Answers [`ReplayKineticRing`] on a private ring; shares nothing with a live bus.
pub struct KineticReplayer;

impl CapabilityProvider<ReplayKineticRing> for KineticReplayer {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, r: KineticReplayRequest<'_>) -> KineticReplayOutcome {
        let (mut prod, mut cons) = create_kinetic_ring(r.capacity.max(1));
        let dropped = r.frames.iter().filter(|f| prod.push(**f).is_err()).count();
        let mut drained = Vec::new();
        while let Ok(f) = cons.pop() {
            drained.push(f);
        }
        let shared = SharedKineticSnapshot::default();
        shared.store(KineticStateSnapshot {
            last_frame_seq: drained.last().map_or(0, |f| f.frame_seq),
            ..KineticStateSnapshot::default()
        });
        KineticReplayOutcome {
            drained,
            dropped,
            snapshot: (*shared.load()).clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtrb_and_arc_swap_kinetic_bus_transports_lock_free() {
        let (mut prod, mut cons) = create_kinetic_ring(8);
        let snap = SharedKineticSnapshot::default();

        prod.push(KineticTickFrame {
            frame_seq: 1,
            timestamp_ms: 16,
            flow_magnitude: 0.42,
            primary_meter: 0.90,
            state_hash: 0x1234,
        })
        .expect("push frame");

        let frame = cons.pop().expect("pop frame");
        assert_eq!(frame.frame_seq, 1);

        snap.store(KineticStateSnapshot {
            lease_active: true,
            drive_mode: "Go".into(),
            active_card_id: "mc.walk_tree".into(),
            last_frame_seq: frame.frame_seq,
        });
        assert_eq!(snap.load().active_card_id, "mc.walk_tree");
        assert!(snap.load().lease_active);
    }
}
