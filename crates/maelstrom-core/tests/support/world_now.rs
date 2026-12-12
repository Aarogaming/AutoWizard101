//! `world_now`: kernel-owned canonical primitives and fixed binary ABI records for the
//! unified snapshot, Co-Pilot shadow stream and out-of-process trainer (`UNIFIED_SUBSTRATE_SPEC_20261211.md`).
//!
//! This module owns only POD/closed-enum data contracts. It opens no process, reads no clock,
//! allocates on no hot path and contains no ambient authority. All values are total: NaN,
//! infinity, out-of-range ratios and zero tick deadlines cannot be represented. Exact replay
//! provenance uses `state_digest`, while trainable structure is carried by bounded gauges,
//! spatial vectors and a locality-preserving Hamming sketch. Registration in `lib.rs` and
//! publication wiring wait for the owning lanes' handoff; the types are verified here offline.

use serde::{Deserialize, Serialize};

/// `UnitRatio`: a closed `[0,1]` value in unsigned Q16. `NaN` and out-of-range inputs are
/// unrepresentable; conversion saturates instead of truncating or panicking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
pub struct UnitRatio(u16);

impl UnitRatio {
    /// Saturating Q16 conversion. Sub-`1.0` fractions keep their low 16 bits.
    #[must_use]
    pub const fn from_q16(raw: u32) -> Self {
        Self(if raw > u16::MAX as u32 {
            u16::MAX
        } else {
            raw as u16
        })
    }

    /// Total integer ratio. A zero denominator maps cleanly to `0`; overshoots saturate.
    #[must_use]
    pub const fn from_num_den(num: u32, den: u32) -> Self {
        if den == 0 {
            Self(0)
        } else {
            let scaled = (num as u64 * u16::MAX as u64) / den as u64;
            Self(if scaled > u16::MAX as u64 {
                u16::MAX
            } else {
                scaled as u16
            })
        }
    }

    /// Raw Q16 bits for deterministic serialization and fixed-point arithmetic.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }
}

/// `BoundedCoord`: Q12 planar coordinate with no `NaN`/infinite representation.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedCoord {
    pub x_q12: i32,
    pub y_q12: i32,
}

/// `NonZeroTicks`: a tick deadline that can never be zero, so a pulse TTL always expires.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NonZeroTicks(u32);

impl NonZeroTicks {
    #[must_use]
    pub const fn from_u32(raw: u32) -> Self {
        Self(if raw == 0 { 1 } else { raw })
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Game-agnostic ontology tags. No title, key, pixel or memory-offset names occur here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanonicalPrimitiveTag {
    MenuTopology,
    ModalDismiss,
    GridSlotSelect,
    VitalGauge,
    CurrencyCounter,
    CooldownGate,
    CapacityGate,
    PlanarFlow2d,
    RadialFlow3d,
    QuestSubgoal,
    HostileTelegraph,
    LeaseBoundary,
    CleanupBoundary,
}

/// `MusclePulseView`: an 8-byte instantaneous kinetic pulse, never a latched key state.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusclePulseView {
    /// Scan code or abstract affordance identifier.
    pub code: u16,
    /// Bounded TTL in milliseconds; the actuator decays to neutral when it expires.
    pub duration_ms: u16,
    /// Stick or cursor vector in signed Q15.
    pub axis_q15: [i16; 2],
}

/// `WorldNowHeader`: 128-byte, cache-line-aligned POD header of the canonical snapshot.
/// `state_digest` is exact provenance only, never a training feature.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldNowHeader {
    pub epoch: u64,
    pub sequence: u64,
    pub capture_qpc_us: u64,
    pub state_digest: [u64; 8],
    /// Bit mask of [`CanonicalPrimitiveTag`]-derived context tags.
    pub ontology_tag_mask: u16,
    /// Marionette detent ceiling from Stage-0 anti-cheat pre-check.
    pub detent: u8,
    /// bit 0 lease held, bit 1 pin verified, bit 2 cleanup verified,
    /// bit 3 takeover latched, bit 4 co-pilot suppressed.
    pub authority_flags: u8,
    pub survival_tier_bits: u8,
    pub autonomy_tier_bits: u8,
    pub ttf_permille: u16,
    /// Explicit padding: keeps the ABI stable when fields are added in a later schema version.
    pub _padding: [u8; 32],
}

/// `ShadowTickFrame`: 512-byte host-to-daemon record. Bounded gauges, spatial vectors and the
/// 1024-bit Hamming-preserving sketch are the learnable features; the digest is provenance.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowTickFrame {
    pub header: WorldNowHeader,
    pub human_action_mask: u64,
    pub pred_action_mask: u64,
    pub action_divergence_q16: u32,
    pub dynamics_surprise_q16: u32,
    pub context_bucket: u16,
    pub ontology_tag_mask: u16,
    /// bit 0 co-pilot, bit 1 surprise spike, bit 2 suppressed, bit 3 holdout.
    pub flags: u8,
    /// Discriminant of the closed `StageOutcome` that followed this tick.
    pub outcome_tag: u8,
    pub executed_engram_id: u32,
    pub reward_progress_delta_q16: i16,
    /// Roles: vital, currency, cooldown, capacity; never game-specific labels.
    pub gauge_tags: [u8; 16],
    pub gauges: [UnitRatio; 16],
    /// Ego-centric 2D flow, 3D frustum/radial delta, UI focus target, hazard vector.
    pub spatial_vectors: [BoundedCoord; 8],
    /// 1024-bit locality-preserving projection folded from ternary HDC / AER retina delta.
    pub sensory_sketch: [u64; 16],
    pub executed_kinetic_pulse: MusclePulseView,
    pub _padding: [u8; 96],
}

/// `ShadowInferenceReply`: 64-byte daemon-to-host reply. Epoch and sequence must match the
/// scored tick; stale, recheck-vetoed or latched replies drop to neutral decay.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowInferenceReply {
    pub epoch: u64,
    pub sequence: u64,
    pub pred_human_action_mask: u64,
    pub pred_next_gauges: [UnitRatio; 4],
    pub pred_surprise_q16: u32,
    pub proposed_kinetic_pulse: MusclePulseView,
    pub proposed_engram_id: u32,
    /// bit 0 no-match, bit 1 degraded fallback, bit 2 graduated bucket.
    pub flags: u8,
    pub _padding: [u8; 15],
}

/// `FallbackReason`: closed set of honest degradation outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    LeaseExpired,
    FocusLost,
    StateSurpriseExceeded,
    StagnationTimeout,
    EpochMismatch,
    IdentityRefused,
}

/// `StageOutcome`: the only co-domain of a chain or loop stage. Every stage is total: it
/// returns one of these values in finite time and never panics or blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageOutcome<T> {
    Completed(T),
    InProgress { ticks_left: NonZeroTicks },
    PreemptedByReflex(u16),
    SuppressedObserveMode,
    NeedsRecheckVeto,
    DegradedFallback(FallbackReason),
}

/// `DecisionSource`: which tier produced a motor proposal. Model policy is admitted only
/// after reflex and crystallized tiers report no match for the graduated context bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionSource {
    SpinalReflex,
    CrystallizedRung,
    ModelPolicy,
}

/// `CandidateMotorIntent`: one model proposal admitted to the dispatch arbitrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateMotorIntent {
    pub epoch: u64,
    pub sequence: u64,
    pub bucket: CanonicalPrimitiveTag,
    pub pulse: MusclePulseView,
    pub ttl: NonZeroTicks,
    pub source: DecisionSource,
    pub fluency_permille: u16,
}

const _: () = {
    assert!(core::mem::size_of::<WorldNowHeader>() == 128);
    assert!(core::mem::size_of::<ShadowTickFrame>() == 512);
    assert!(core::mem::size_of::<ShadowInferenceReply>() == 64);
    assert!(core::mem::align_of::<ShadowTickFrame>() == 64);
    assert!(core::mem::align_of::<ShadowInferenceReply>() == 64);
};
