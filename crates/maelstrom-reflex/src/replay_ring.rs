//! `replay_ring`: Fixed-capacity policy replay and DAgger telemetry ring buffer.
//!
//! Captures continuous state-action-intent transitions during autonomous execution,
//! user takeovers, and supervisor pauses. Provides lock-free circular overwriting,
//! trailing trajectory window extraction, intervention filtering, and batch sampling
//! for offline policy improvement and model fine-tuning.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.telemetry.replay-ring",
        inputs: &["policy-transitions"],
        outputs: &["retained-transitions", "metrics"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::{ControlAction, Intent, ObservationFrame};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

/// Why an intervention or demonstration was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterventionReason {
    /// Normal autonomous execution step.
    Autonomous,
    /// User took over control via keyboard or mouse movement (sustained quiet latch).
    HumanTakeover,
    /// Arbiter confidence threshold gate tripped, delegating to expert fallback.
    ArbiterRejection,
    /// Watchdog detected stall or progress timeout.
    WatchdogTimeout,
    /// Safety gate or unverified state tripped an emergency halt.
    SafetyHalt,
    /// Explicit human demonstration / teaching session.
    Demonstration,
}

impl InterventionReason {
    pub const fn is_intervention(&self) -> bool {
        !matches!(self, Self::Autonomous)
    }

    pub const fn label(&self) -> &'static str {
        match self {
            Self::Autonomous => "autonomous",
            Self::HumanTakeover => "human-takeover",
            Self::ArbiterRejection => "arbiter-rejection",
            Self::WatchdogTimeout => "watchdog-timeout",
            Self::SafetyHalt => "safety-halt",
            Self::Demonstration => "demonstration",
        }
    }
}

/// A recorded policy transition tuple for behavioral cloning and DAgger.
#[derive(Debug, Clone, PartialEq)]
pub struct PolicyTransition {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub intent: Intent,
    pub observation: ObservationFrame,
    pub proposed_action: Option<ControlAction>,
    pub action_taken: ControlAction,
    pub confidence: f32,
    pub reason: InterventionReason,
}

/// Errors encountered when querying the replay ring buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayError {
    BufferEmpty,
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

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BufferEmpty => write!(f, "Replay buffer is empty"),
            Self::SequenceEvicted {
                requested,
                oldest_available,
            } => {
                write!(
                    f,
                    "Sequence {} has been evicted (oldest: {})",
                    requested, oldest_available
                )
            }
            Self::FutureSequence {
                requested,
                latest_available,
            } => {
                write!(
                    f,
                    "Sequence {} not yet recorded (latest: {})",
                    requested, latest_available
                )
            }
            Self::LockPoisoned => write!(f, "Replay ring lock poisoned"),
        }
    }
}

impl std::error::Error for ReplayError {}

/// Telemetry metrics for the replay ring buffer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReplayMetrics {
    pub total_recorded: u64,
    pub interventions_recorded: u64,
    pub evicted_count: u64,
    pub active_count: usize,
    pub capacity: usize,
}

/// Pre-allocated, fixed-capacity circular ring buffer for policy transitions and human takeovers.
pub struct TakeoverReplayRing {
    capacity: usize,
    slots: Vec<RwLock<Option<PolicyTransition>>>,
    total_recorded: AtomicU64,
    interventions_recorded: AtomicU64,
}

impl TakeoverReplayRing {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(4);
        let mut slots = Vec::with_capacity(cap);
        for _ in 0..cap {
            slots.push(RwLock::new(None));
        }
        Self {
            capacity: cap,
            slots,
            total_recorded: AtomicU64::new(0),
            interventions_recorded: AtomicU64::new(0),
        }
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    #[inline]
    pub fn total_recorded(&self) -> u64 {
        self.total_recorded.load(Ordering::SeqCst)
    }

    #[inline]
    pub fn len(&self) -> usize {
        let total = self.total_recorded();
        (total as usize).min(self.capacity)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.total_recorded() == 0
    }

    #[inline]
    pub fn latest_sequence(&self) -> Option<u64> {
        let total = self.total_recorded();
        if total == 0 {
            None
        } else {
            Some(total - 1)
        }
    }

    #[inline]
    pub fn oldest_available_sequence(&self) -> Option<u64> {
        let total = self.total_recorded();
        if total == 0 {
            None
        } else {
            Some(total.saturating_sub(self.capacity as u64))
        }
    }

    pub fn metrics(&self) -> ReplayMetrics {
        let total = self.total_recorded();
        let active = (total as usize).min(self.capacity);
        let evicted = total.saturating_sub(self.capacity as u64);
        ReplayMetrics {
            total_recorded: total,
            interventions_recorded: self.interventions_recorded.load(Ordering::Relaxed),
            evicted_count: evicted,
            active_count: active,
            capacity: self.capacity,
        }
    }

    /// Records a new policy transition into the ring buffer, overwriting the oldest slot if full.
    pub fn record(
        &self,
        timestamp_us: u64,
        intent: Intent,
        observation: ObservationFrame,
        proposed_action: Option<ControlAction>,
        action_taken: ControlAction,
        confidence: f32,
        reason: InterventionReason,
    ) -> Result<u64, ReplayError> {
        if reason.is_intervention() {
            self.interventions_recorded.fetch_add(1, Ordering::Relaxed);
        }

        let seq = self.total_recorded.fetch_add(1, Ordering::SeqCst);
        let slot_idx = (seq as usize) % self.capacity;

        let transition = PolicyTransition {
            sequence: seq,
            timestamp_us,
            intent,
            observation,
            proposed_action,
            action_taken,
            confidence: confidence.clamp(0.0, 1.0),
            reason,
        };

        let mut slot = self.slots[slot_idx]
            .write()
            .map_err(|_| ReplayError::LockPoisoned)?;
        *slot = Some(transition);

        Ok(seq)
    }

    /// Retrieves a transition by its global sequence number if it hasn't been evicted.
    pub fn get_by_sequence(&self, sequence: u64) -> Result<PolicyTransition, ReplayError> {
        let total = self.total_recorded();
        if total == 0 {
            return Err(ReplayError::BufferEmpty);
        }
        if sequence >= total {
            return Err(ReplayError::FutureSequence {
                requested: sequence,
                latest_available: total - 1,
            });
        }
        let oldest = total.saturating_sub(self.capacity as u64);
        if sequence < oldest {
            return Err(ReplayError::SequenceEvicted {
                requested: sequence,
                oldest_available: oldest,
            });
        }

        let slot_idx = (sequence as usize) % self.capacity;
        let slot = self.slots[slot_idx]
            .read()
            .map_err(|_| ReplayError::LockPoisoned)?;

        match &*slot {
            Some(t) if t.sequence == sequence => Ok(t.clone()),
            _ => Err(ReplayError::SequenceEvicted {
                requested: sequence,
                oldest_available: oldest,
            }),
        }
    }

    /// Retrieves the trailing window of `window_size` transitions up to the latest recorded step.
    pub fn get_recent_window(&self, window_size: usize) -> Vec<PolicyTransition> {
        let total = self.total_recorded();
        if total == 0 || window_size == 0 {
            return Vec::new();
        }

        let oldest = total.saturating_sub(self.capacity as u64);
        let count = window_size.min((total - oldest) as usize);
        let start_seq = total - count as u64;

        let mut out = Vec::with_capacity(count);
        for seq in start_seq..total {
            if let Ok(t) = self.get_by_sequence(seq) {
                out.push(t);
            }
        }
        out
    }

    /// Filters and returns all currently retained transitions that represent human takeovers or interventions.
    pub fn get_interventions_only(&self) -> Vec<PolicyTransition> {
        let total = self.total_recorded();
        if total == 0 {
            return Vec::new();
        }

        let oldest = total.saturating_sub(self.capacity as u64);
        let mut out = Vec::new();

        for seq in oldest..total {
            if let Ok(t) = self.get_by_sequence(seq) {
                if t.reason.is_intervention() {
                    out.push(t);
                }
            }
        }
        out
    }

    /// Uniformly samples a minibatch of `batch_size` transitions across the active ring buffer.
    pub fn sample_minibatch(&self, batch_size: usize, seed: u64) -> Vec<PolicyTransition> {
        let total = self.total_recorded();
        if total == 0 || batch_size == 0 {
            return Vec::new();
        }

        let oldest = total.saturating_sub(self.capacity as u64);
        let available = (total - oldest) as usize;
        let sample_n = batch_size.min(available);

        let mut rng_state = if seed == 0 { 0x853c49e6748fea9b } else { seed };
        let mut out = Vec::with_capacity(sample_n);

        for _ in 0..sample_n {
            // XorShift64
            rng_state ^= rng_state >> 12;
            rng_state ^= rng_state << 25;
            rng_state ^= rng_state >> 27;
            let offset = (rng_state % (available as u64)) as usize;
            let seq = oldest + offset as u64;

            if let Ok(t) = self.get_by_sequence(seq) {
                out.push(t);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn make_test_intent(name: &str) -> Intent {
        Intent {
            id: Uuid::new_v4(),
            card_id: Uuid::new_v4(),
            name: name.into(),
            target_description: "Target".into(),
            required_confidence: 0.85,
        }
    }

    #[test]
    fn test_replay_ring_initialization() {
        let ring = TakeoverReplayRing::new(10);
        assert_eq!(ring.capacity(), 10);
        assert_eq!(ring.len(), 0);
        assert!(ring.is_empty());
        assert_eq!(ring.latest_sequence(), None);
        assert_eq!(ring.oldest_available_sequence(), None);
        assert_eq!(ring.metrics().total_recorded, 0);
    }

    #[test]
    fn test_record_transitions_and_retrieve_latest() {
        let ring = TakeoverReplayRing::new(5);
        let intent = make_test_intent("CastFirecat");
        let obs = ObservationFrame::default();

        let seq0 = ring
            .record(
                1000,
                intent.clone(),
                obs.clone(),
                Some(ControlAction::NoOp),
                ControlAction::CastCard {
                    card_id: intent.card_id,
                },
                0.95,
                InterventionReason::Autonomous,
            )
            .unwrap();
        assert_eq!(seq0, 0);
        assert_eq!(ring.len(), 1);
        assert_eq!(ring.latest_sequence(), Some(0));

        let retrieved = ring.get_by_sequence(0).unwrap();
        assert_eq!(retrieved.sequence, 0);
        assert_eq!(retrieved.timestamp_us, 1000);
        assert_eq!(retrieved.reason, InterventionReason::Autonomous);
        assert_eq!(retrieved.confidence, 0.95);
    }

    #[test]
    fn test_circular_overwrite_and_eviction() {
        let ring = TakeoverReplayRing::new(4);
        let intent = make_test_intent("Step");
        let obs = ObservationFrame::default();

        // Record 8 transitions (0..8) into 4-slot ring
        for i in 0..8 {
            ring.record(
                i * 100,
                intent.clone(),
                obs.clone(),
                None,
                ControlAction::NoOp,
                1.0,
                if i % 2 == 0 {
                    InterventionReason::Autonomous
                } else {
                    InterventionReason::HumanTakeover
                },
            )
            .unwrap();
        }

        assert_eq!(ring.total_recorded(), 8);
        assert_eq!(ring.len(), 4);
        assert_eq!(ring.latest_sequence(), Some(7));
        assert_eq!(ring.oldest_available_sequence(), Some(4));

        let metrics = ring.metrics();
        assert_eq!(metrics.total_recorded, 8);
        assert_eq!(metrics.evicted_count, 4);
        assert_eq!(metrics.interventions_recorded, 4);

        // Evicted sequences 0..4 fail
        assert_eq!(
            ring.get_by_sequence(1),
            Err(ReplayError::SequenceEvicted {
                requested: 1,
                oldest_available: 4
            })
        );

        // Active sequences 4..8 succeed
        assert_eq!(ring.get_by_sequence(4).unwrap().sequence, 4);
        assert_eq!(ring.get_by_sequence(7).unwrap().sequence, 7);

        // Future sequence fails
        assert_eq!(
            ring.get_by_sequence(10),
            Err(ReplayError::FutureSequence {
                requested: 10,
                latest_available: 7
            })
        );
    }

    #[test]
    fn test_intervention_filtering_and_windowing() {
        let ring = TakeoverReplayRing::new(10);
        let intent = make_test_intent("Quest");
        let obs = ObservationFrame::default();

        // Record sequence: 0: Auto, 1: Auto, 2: HumanTakeover, 3: Auto, 4: SafetyHalt
        ring.record(
            100,
            intent.clone(),
            obs.clone(),
            None,
            ControlAction::NoOp,
            1.0,
            InterventionReason::Autonomous,
        )
        .unwrap();
        ring.record(
            200,
            intent.clone(),
            obs.clone(),
            None,
            ControlAction::NoOp,
            1.0,
            InterventionReason::Autonomous,
        )
        .unwrap();
        ring.record(
            300,
            intent.clone(),
            obs.clone(),
            None,
            ControlAction::PassTurn,
            0.4,
            InterventionReason::HumanTakeover,
        )
        .unwrap();
        ring.record(
            400,
            intent.clone(),
            obs.clone(),
            None,
            ControlAction::NoOp,
            1.0,
            InterventionReason::Autonomous,
        )
        .unwrap();
        ring.record(
            500,
            intent.clone(),
            obs.clone(),
            None,
            ControlAction::FleeCombat,
            0.2,
            InterventionReason::SafetyHalt,
        )
        .unwrap();

        let interventions = ring.get_interventions_only();
        assert_eq!(interventions.len(), 2);
        assert_eq!(interventions[0].sequence, 2);
        assert_eq!(interventions[0].reason, InterventionReason::HumanTakeover);
        assert_eq!(interventions[1].sequence, 4);
        assert_eq!(interventions[1].reason, InterventionReason::SafetyHalt);

        // Trailing window of 3 items should give sequences [2, 3, 4]
        let window = ring.get_recent_window(3);
        assert_eq!(window.len(), 3);
        assert_eq!(window[0].sequence, 2);
        assert_eq!(window[1].sequence, 3);
        assert_eq!(window[2].sequence, 4);
    }

    #[test]
    fn test_random_minibatch_sampling() {
        let ring = TakeoverReplayRing::new(20);
        let intent = make_test_intent("Combat");
        let obs = ObservationFrame::default();

        for i in 0..15 {
            ring.record(
                i * 10,
                intent.clone(),
                obs.clone(),
                None,
                ControlAction::NoOp,
                1.0,
                InterventionReason::Autonomous,
            )
            .unwrap();
        }

        let batch = ring.sample_minibatch(5, 42);
        assert_eq!(batch.len(), 5);
        for item in &batch {
            assert!(item.sequence < 15);
        }
    }
}
