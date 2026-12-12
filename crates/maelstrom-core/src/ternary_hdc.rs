#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `ternary_hdc`: `10,240`-trit (`2.5 KiB` `#[repr(C)]`) Balanced-Ternary Hyperdimensional
//! Computing (`HDC`) encoder, `4×4` Online Self-Organizing Map (`SOM`) screen-to-deck clusterer,
//! and fixed `4 KiB` `#[repr(C)]` `CountMinSketch4x256` streaming frequency/anomaly detector
//! (`PROP-UI-STATE-01`, `PROP-CLASSIC-ML-01`, `PROP-AUTOFILL-RUST-01`, `PROP-SOAK-01`).
//!
//! # Architecture & Zero-Bloat Invariants
//! 1. **Microsecond 1-Shot Multimodal Binding (`TernaryHv10k`):**
//!    Packs `10,240` Balanced Trits (`{-1, 0, +1}`) into two `160 × u64` bit-planes (`pos_words`,
//!    `neg_words` = `2,560` bytes). Elementwise binding (`⊗`), sequence permutation, and inner
//!    products execute via pure 64-bit bitwise logic + `POPCNT` (`0` multiplications, `0` heap).
//! 2. **Topological Deck Discovery (`OnlineTernarySom`):**
//!    Maintains a `4×4` (`16`-island) Kohonen map of [`TernaryHv10k`] prototypes (`~40 KiB` total)
//!    that clusters unlabeled multimodal observations into active decks (*Combat*, *Menus*,
//!    *Inventory*, *Modal Popup*) and triggers event-gated VLM minting *only* when similarity falls
//!    below `min_cosine_permille`.
//! 3. **Bounded `O(1)` Streaming Telemetry (`CountMinSketch4x256`):**
//!    Hashes high-rate state transitions, audio cues, or card dispatches into a fixed `4 × 256`
//!    `u32` matrix (`4,096` bytes forever), catching heavy-hitter oscillation loops and novel `1`-count
//!    transitions with zero memory growth over multi-hour soaks.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.classify.ternary-hdc",
        inputs: &["multimodal-frame"],
        outputs: &["screen-cluster", "route-verdict"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::multi_radix_frame::{TernaryBitPlane64x64, BITMASK_WORDS};

/// Number of `u64` words per bit-plane (`160 × 64 = 10,240` trits).
pub const HV_WORDS: usize = 160;

/// Total Balanced-Ternary dimension (`10,240` trits).
pub const HV_TRITS: usize = HV_WORDS * 64;

/// Side length (`4`) of the `4×4` topological [`OnlineTernarySom`] grid.
pub const SOM_SIDE: usize = 4;

/// Total prototype islands (`16`) in [`OnlineTernarySom`].
pub const SOM_NODES: usize = SOM_SIDE * SOM_SIDE;

/// Number of pairwise-independent hash rows (`4`) in [`CountMinSketch4x256`].
pub const CMS_ROWS: usize = 4;

/// Number of counters per hash row (`256`, `4 × 256 × 4 B = 4,096 B`) in [`CountMinSketch4x256`].
pub const CMS_COLS: usize = 256;

// Domain-separation SplitMix64 role constants (golden-ratio derived odd constants).
const ROLE_WINDOW_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
const ROLE_AUDIO_SEED: u64 = 0xBF58_476D_1CE4_E5B9;
const ROLE_ACTION_SEED: u64 = 0x94D0_49BB_1331_11EB;
const ROLE_PATCH_BLOCK_SEED: u64 = 0xD6E8_FEB8_6659_FD93;

/// hot_path
///
/// Deterministic 64-bit SplitMix64 mixer (`0` state outside register).
#[inline]
#[must_use]
pub const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// hot_path
///
/// Exact integer square root for `u64` (`0` float conversions).
#[inline]
#[must_use]
const fn isqrt_u64(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = (x + 1) >> 1;
    while y < x {
        x = y;
        y = (x + n / x) >> 1;
    }
    x
}

/// `10,240`-trit (`2,560`-byte `#[repr(C)]`) 2-bit-plane Balanced-Ternary hypervector (`{-1, 0, +1}`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TernaryHv10k {
    /// Bit `1` where trit `i` is `+1`.
    pub pos_words: [u64; HV_WORDS],
    /// Bit `1` where trit `i` is `-1` (mutually exclusive with `pos_words`).
    pub neg_words: [u64; HV_WORDS],
}

impl Default for TernaryHv10k {
    fn default() -> Self {
        Self::zero()
    }
}

impl TernaryHv10k {
    /// All-zero (`10,240` neutral `0` trits) hypervector.
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            pos_words: [0u64; HV_WORDS],
            neg_words: [0u64; HV_WORDS],
        }
    }

    /// hot_path
    ///
    /// Deterministically expands `seed` into a quasi-orthogonal `~50%` active (`25%` `+1`,
    /// `25%` `-1`, `50%` `0`) Balanced-Ternary hypervector on the stack.
    #[must_use]
    pub const fn from_seed(seed: u64) -> Self {
        let mut pos = [0u64; HV_WORDS];
        let mut neg = [0u64; HV_WORDS];
        let mut w = 0usize;
        while w < HV_WORDS {
            let a = splitmix64(seed ^ ((w as u64).wrapping_mul(0x517C_C1B7_2722_0A95)));
            let b = splitmix64(a ^ 0xA5A5_5A5A_F0F0_0F0F);
            pos[w] = a & b;
            neg[w] = a & !b;
            w += 1;
        }
        Self {
            pos_words: pos,
            neg_words: neg,
        }
    }

    /// hot_path
    ///
    /// Elementwise Balanced-Ternary binding (`⊗`, exact trit multiplication with zero `MUL` ops).
    #[inline]
    #[must_use]
    pub const fn bind(&self, other: &Self) -> Self {
        let mut pos = [0u64; HV_WORDS];
        let mut neg = [0u64; HV_WORDS];
        let mut w = 0usize;
        while w < HV_WORDS {
            pos[w] =
                (self.pos_words[w] & other.pos_words[w]) | (self.neg_words[w] & other.neg_words[w]);
            neg[w] =
                (self.pos_words[w] & other.neg_words[w]) | (self.neg_words[w] & other.pos_words[w]);
            w += 1;
        }
        Self {
            pos_words: pos,
            neg_words: neg,
        }
    }

    /// hot_path
    ///
    /// Cyclic 64-trit word permutation encoding ordered temporal/structural position.
    #[inline]
    #[must_use]
    pub const fn permute_words(&self, word_shift: usize) -> Self {
        let shift = word_shift % HV_WORDS;
        if shift == 0 {
            return *self;
        }
        let mut pos = [0u64; HV_WORDS];
        let mut neg = [0u64; HV_WORDS];
        let mut w = 0usize;
        while w < HV_WORDS {
            let dst = (w + shift) % HV_WORDS;
            pos[dst] = self.pos_words[w];
            neg[dst] = self.neg_words[w];
            w += 1;
        }
        Self {
            pos_words: pos,
            neg_words: neg,
        }
    }

    /// hot_path
    ///
    /// Counts non-zero (`+1` or `-1`) active trits (`L0` / `L2²` norm for `{-1, 0, +1}`).
    #[inline]
    #[must_use]
    pub const fn active_trits(&self) -> u32 {
        let mut total = 0u32;
        let mut w = 0usize;
        while w < HV_WORDS {
            total += (self.pos_words[w] | self.neg_words[w]).count_ones();
            w += 1;
        }
        total
    }

    /// hot_path
    ///
    /// Zero-multiply exact inner product across all `10,240` trits.
    #[inline]
    #[must_use]
    pub const fn dot_zero_multiply(&self, other: &Self) -> i32 {
        let mut score = 0i32;
        let mut w = 0usize;
        while w < HV_WORDS {
            let same =
                (self.pos_words[w] & other.pos_words[w]) | (self.neg_words[w] & other.neg_words[w]);
            let opp =
                (self.pos_words[w] & other.neg_words[w]) | (self.neg_words[w] & other.pos_words[w]);
            score += same.count_ones() as i32;
            score -= opp.count_ones() as i32;
            w += 1;
        }
        score
    }

    /// hot_path
    ///
    /// Integer cosine similarity in permille (`-1000..=1000`, `0` floats, `0` heap).
    #[inline]
    #[must_use]
    pub const fn cosine_permille(&self, other: &Self) -> i32 {
        let na = self.active_trits() as u64;
        let nb = other.active_trits() as u64;
        if na == 0 || nb == 0 {
            return 0;
        }
        let denom = isqrt_u64(na * nb);
        if denom == 0 {
            return 0;
        }
        let dot = self.dot_zero_multiply(other) as i64;
        let scaled = (dot * 1000) / (denom as i64);
        if scaled > 1000 {
            1000
        } else if scaled < -1000 {
            -1000
        } else {
            scaled as i32
        }
    }

    /// hot_path
    ///
    /// 1-shot superposition (`+`) of `vectors` using elementwise integer vote threshold `min_margin`
    /// (`>= 1`), collapsing back into a clean Balanced-Ternary `TernaryHv10k` with zero heap use.
    #[must_use]
    pub fn bundle_majority(vectors: &[Self], min_margin: i16) -> Self {
        if vectors.is_empty() {
            return Self::zero();
        }
        let margin = if min_margin < 1 { 1 } else { min_margin };
        let mut out = Self::zero();
        let mut w = 0usize;
        while w < HV_WORDS {
            let mut pos_w = 0u64;
            let mut neg_w = 0u64;
            let mut bit = 0usize;
            while bit < 64 {
                let mask = 1u64 << bit;
                let mut sum = 0i16;
                let mut vi = 0usize;
                while vi < vectors.len() {
                    if (vectors[vi].pos_words[w] & mask) != 0 {
                        sum = sum.saturating_add(1);
                    } else if (vectors[vi].neg_words[w] & mask) != 0 {
                        sum = sum.saturating_sub(1);
                    }
                    vi += 1;
                }
                if sum >= margin {
                    pos_w |= mask;
                } else if sum <= -margin {
                    neg_w |= mask;
                }
                bit += 1;
            }
            out.pos_words[w] = pos_w;
            out.neg_words[w] = neg_w;
            w += 1;
        }
        out
    }

    /// hot_path
    ///
    /// Stochastic-deterministic trit blend moving `self` toward `target` at `rate_permille`
    /// (`0..=1000`, `1000` = exact copy) using SplitMix64 word masks (`0` floats, `0` heap).
    #[must_use]
    pub const fn blend_toward(&self, target: &Self, rate_permille: u16, epoch_seed: u64) -> Self {
        if rate_permille == 0 {
            return *self;
        }
        if rate_permille >= 1000 {
            return *target;
        }
        // Build a 64-bit mask per word with expected bit density ≈ rate_permille / 1000
        // via 3-bit / 4-bit dyadic coin combinations.
        let mut pos = [0u64; HV_WORDS];
        let mut neg = [0u64; HV_WORDS];
        let mut w = 0usize;
        while w < HV_WORDS {
            let r0 = splitmix64(epoch_seed ^ (w as u64));
            let r1 = splitmix64(r0 ^ 0x5555_AAAA_5555_AAAA);
            let r2 = splitmix64(r1 ^ 0x1234_5678_9ABC_DEF0);
            let select_mask = if rate_permille >= 750 {
                r0 | r1 // ~75% trits updated
            } else if rate_permille >= 500 {
                r0 // ~50% trits updated
            } else if rate_permille >= 250 {
                r0 & r1 // ~25% trits updated
            } else {
                r0 & r1 & r2 // ~12.5% trits updated
            };
            pos[w] = (self.pos_words[w] & !select_mask) | (target.pos_words[w] & select_mask);
            neg[w] = (self.neg_words[w] & !select_mask) | (target.neg_words[w] & select_mask);
            w += 1;
        }
        Self {
            pos_words: pos,
            neg_words: neg,
        }
    }
}

/// hot_path
///
/// Encodes `(window_signature, 64×64 patch plane, audio_cue_hash, last_action_hash)` into a single
/// `10,240`-trit [`TernaryHv10k`] on the stack (`0` heap allocations).
#[must_use]
pub fn encode_multimodal_frame(
    window_signature: u64,
    patch_plane: &TernaryBitPlane64x64,
    audio_cue_hash: u64,
    last_action_hash: u64,
) -> TernaryHv10k {
    let win_hv =
        TernaryHv10k::from_seed(ROLE_WINDOW_SEED).bind(&TernaryHv10k::from_seed(window_signature));
    let aud_hv =
        TernaryHv10k::from_seed(ROLE_AUDIO_SEED).bind(&TernaryHv10k::from_seed(audio_cue_hash));
    let act_hv = TernaryHv10k::from_seed(ROLE_ACTION_SEED)
        .bind(&TernaryHv10k::from_seed(last_action_hash))
        .permute_words(3);

    // Tile the 64-word `64×64` patch plane across the 160-word HV and bind with spatial role basis.
    let mut patch_expanded = TernaryHv10k::zero();
    let mut w = 0usize;
    while w < HV_WORDS {
        let src = w % BITMASK_WORDS;
        patch_expanded.pos_words[w] =
            patch_plane.pos_words[src].rotate_left((w / BITMASK_WORDS) as u32 * 7);
        patch_expanded.neg_words[w] =
            patch_plane.neg_words[src].rotate_left((w / BITMASK_WORDS) as u32 * 7);
        w += 1;
    }
    let patch_hv = TernaryHv10k::from_seed(ROLE_PATCH_BLOCK_SEED).bind(&patch_expanded);

    TernaryHv10k::bundle_majority(&[win_hv, patch_hv, aud_hv, act_hv], 1)
}

/// Routing verdict returned when matching a live [`TernaryHv10k`] against [`OnlineTernarySom`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SomRouteVerdict {
    /// Matched a known topological island at or above `min_cosine_permille`.
    MatchedDeck {
        /// Winning SOM node index (`0..16`).
        node_index: usize,
        /// Assigned symbolic deck tag (e.g., `"combat"`, `"inventory"`).
        deck_id: String,
        /// Cosine similarity in permille (`-1000..=1000`).
        cosine_permille: i32,
    },
    /// No SOM prototype cleared `min_cosine_permille`; wake event-gated VLM to mint a card/deck.
    NovelScreenWakeVlm {
        /// Closest node index (`0..16`).
        closest_node_index: usize,
        /// Best observed cosine similarity in permille.
        best_cosine_permille: i32,
    },
}

/// `4×4` (`16`-node) Online Kohonen Self-Organizing Map over [`TernaryHv10k`] state vectors.
#[derive(Debug, Clone)]
pub struct OnlineTernarySom {
    prototypes: Vec<TernaryHv10k>,
    deck_labels: [String; SOM_NODES],
    hit_counts: [u32; SOM_NODES],
    step_epoch: u64,
}

impl Default for OnlineTernarySom {
    fn default() -> Self {
        Self::new(0xC0FF_EE00_2026_1201)
    }
}

impl OnlineTernarySom {
    /// Initializes a `4×4` topological SOM with deterministic quasi-orthogonal seed prototypes.
    #[must_use]
    pub fn new(base_seed: u64) -> Self {
        let mut prototypes = Vec::with_capacity(SOM_NODES);
        let mut idx = 0usize;
        while idx < SOM_NODES {
            prototypes.push(TernaryHv10k::from_seed(splitmix64(
                base_seed ^ (idx as u64),
            )));
            idx += 1;
        }
        let deck_labels = core::array::from_fn(|idx| {
            let mut s = String::from("island_");
            let hi = (idx / 10) as u8;
            let lo = (idx % 10) as u8;
            if hi > 0 {
                s.push(char::from(b'0' + hi));
            }
            s.push(char::from(b'0' + lo));
            s
        });
        Self {
            prototypes,
            deck_labels,
            hit_counts: [0u32; SOM_NODES],
            step_epoch: 0,
        }
    }

    /// Assigns a human- or VLM-curated `deck_id` label to topological island `node_index` (`0..16`).
    pub fn assign_deck_label(&mut self, node_index: usize, deck_id: impl Into<String>) -> bool {
        if node_index >= SOM_NODES {
            return false;
        }
        self.deck_labels[node_index] = deck_id.into();
        true
    }

    /// Pins `prototype` directly into `node_index` (`1`-shot screen registration) and labels its deck.
    pub fn pin_one_shot_prototype(
        &mut self,
        node_index: usize,
        prototype: TernaryHv10k,
        deck_id: impl Into<String>,
    ) -> bool {
        if node_index >= SOM_NODES {
            return false;
        }
        self.prototypes[node_index] = prototype;
        self.deck_labels[node_index] = deck_id.into();
        self.hit_counts[node_index] = self.hit_counts[node_index].saturating_add(1);
        true
    }

    /// Finds the Best-Matching Unit `(node_index, cosine_permille)` across all `16` islands.
    #[must_use]
    pub fn best_matching_unit(&self, sample: &TernaryHv10k) -> (usize, i32) {
        let mut best_idx = 0usize;
        let mut best_cos = i32::MIN;
        let mut i = 0usize;
        while i < SOM_NODES {
            let cos = self.prototypes[i].cosine_permille(sample);
            if cos > best_cos {
                best_cos = cos;
                best_idx = i;
            }
            i += 1;
        }
        (best_idx, best_cos)
    }

    /// Routes `sample` to a matched deck or signals [`SomRouteVerdict::NovelScreenWakeVlm`].
    #[must_use]
    pub fn classify_screen(
        &self,
        sample: &TernaryHv10k,
        min_cosine_permille: i32,
    ) -> SomRouteVerdict {
        let (bmu, cos) = self.best_matching_unit(sample);
        if cos >= min_cosine_permille {
            SomRouteVerdict::MatchedDeck {
                node_index: bmu,
                deck_id: self.deck_labels[bmu].clone(),
                cosine_permille: cos,
            }
        } else {
            SomRouteVerdict::NovelScreenWakeVlm {
                closest_node_index: bmu,
                best_cosine_permille: cos,
            }
        }
    }

    /// Performs one online Kohonen topological update around the BMU (`Manhattan distance <= 1`
    /// on the `4×4` torus-free grid) and returns the winning `node_index`.
    pub fn observe_and_adapt(
        &mut self,
        sample: &TernaryHv10k,
        bmu_rate_permille: u16,
        neighbor_rate_permille: u16,
    ) -> usize {
        self.step_epoch = self.step_epoch.saturating_add(1);
        let (bmu, _) = self.best_matching_unit(sample);
        self.hit_counts[bmu] = self.hit_counts[bmu].saturating_add(1);

        let bx = (bmu % SOM_SIDE) as isize;
        let by = (bmu / SOM_SIDE) as isize;
        let mut idx = 0usize;
        while idx < SOM_NODES {
            let nx = (idx % SOM_SIDE) as isize;
            let ny = (idx / SOM_SIDE) as isize;
            let manhattan = (bx - nx).abs() + (by - ny).abs();
            if manhattan == 0 {
                self.prototypes[idx] = self.prototypes[idx].blend_toward(
                    sample,
                    bmu_rate_permille,
                    self.step_epoch ^ (idx as u64),
                );
            } else if manhattan == 1 {
                self.prototypes[idx] = self.prototypes[idx].blend_toward(
                    sample,
                    neighbor_rate_permille,
                    self.step_epoch ^ ((idx as u64) << 8),
                );
            }
            idx += 1;
        }
        bmu
    }

    /// Returns per-node hit counts recorded across `observe_and_adapt` / `pin_one_shot_prototype`.
    #[must_use]
    pub const fn hit_counts(&self) -> &[u32; SOM_NODES] {
        &self.hit_counts
    }
}

/// Fixed `4 KiB` (`4 × 256 × u32`) `#[repr(C)]` Count-Min Sketch for `O(1)` bounded-memory
/// heavy-hitter loop detection and rare-transition discovery (`PROP-SOAK-01`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountMinSketch4x256 {
    /// Pairwise-independent `4 × 256` saturating `u32` counter table (`4,096` bytes total).
    pub counters: [[u32; CMS_COLS]; CMS_ROWS],
    /// Total observations ingested since creation or reset.
    pub total_events: u64,
}

impl Default for CountMinSketch4x256 {
    fn default() -> Self {
        Self::new()
    }
}

impl CountMinSketch4x256 {
    const ROW_SEEDS: [u64; CMS_ROWS] = [
        0x243F_6A88_85A3_08D3,
        0x1319_8A2E_0370_7344,
        0xA409_3822_299F_31D0,
        0x082E_FA98_EC4E_6C89,
    ];

    /// Creates an empty `4 KiB` Count-Min Sketch on the stack.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counters: [[0u32; CMS_COLS]; CMS_ROWS],
            total_events: 0,
        }
    }

    /// hot_path
    ///
    /// Records one occurrence of `event_key` and returns its post-increment Count-Min frequency
    /// upper bound (`1` means novel/rare transition; `>= spike_threshold` flags heavy-hitter loops).
    #[inline]
    pub fn observe(&mut self, event_key: u64) -> u32 {
        self.total_events = self.total_events.saturating_add(1);
        let mut min_est = u32::MAX;
        let mut r = 0usize;
        while r < CMS_ROWS {
            let col = (splitmix64(event_key ^ Self::ROW_SEEDS[r]) & 0xFF) as usize;
            let next = self.counters[r][col].saturating_add(1);
            self.counters[r][col] = next;
            if next < min_est {
                min_est = next;
            }
            r += 1;
        }
        min_est
    }

    /// hot_path
    ///
    /// Read-only `O(1)` Count-Min frequency estimate for `event_key`.
    #[inline]
    #[must_use]
    pub const fn estimate(&self, event_key: u64) -> u32 {
        let mut min_est = u32::MAX;
        let mut r = 0usize;
        while r < CMS_ROWS {
            let col = (splitmix64(event_key ^ Self::ROW_SEEDS[r]) & 0xFF) as usize;
            let c = self.counters[r][col];
            if c < min_est {
                min_est = c;
            }
            r += 1;
        }
        min_est
    }

    /// hot_path
    ///
    /// Halves all `1,024` counters (`>>= 1`) in place for bounded exponential window decay.
    pub fn halve_decay(&mut self) {
        let mut r = 0usize;
        while r < CMS_ROWS {
            let mut c = 0usize;
            while c < CMS_COLS {
                self.counters[r][c] >>= 1;
                c += 1;
            }
            r += 1;
        }
        self.total_events >>= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multi_radix_frame::Trit;

    #[test]
    fn ternary_hv10k_quasi_orthogonality_binding_and_multimodal_encoding() {
        assert_eq!(core::mem::size_of::<TernaryHv10k>(), 2560);
        let a = TernaryHv10k::from_seed(1);
        let b = TernaryHv10k::from_seed(2);

        // Self-similarity = 1000 permille; distinct random seeds are quasi-orthogonal (|cos| < 80).
        assert_eq!(a.cosine_permille(&a), 1000);
        assert!(a.cosine_permille(&b).abs() < 80);

        // Binding A ⊗ B produces a third vector nearly orthogonal to both A and B!
        let bound = a.bind(&b);
        assert!(bound.cosine_permille(&a).abs() < 80);
        assert!(bound.cosine_permille(&b).abs() < 80);

        // Multimodal frame encoding matches identical screen and diverges on different window/patches.
        let mut plane1 = TernaryBitPlane64x64::new();
        plane1.set(10, 10, Trit::Pos);
        let hv1 = encode_multimodal_frame(0x1111, &plane1, 0x2222, 0x3333);
        let hv1_same = encode_multimodal_frame(0x1111, &plane1, 0x2222, 0x3333);
        let hv_other =
            encode_multimodal_frame(0x9999, &TernaryBitPlane64x64::new(), 0x8888, 0x7777);
        assert_eq!(hv1.cosine_permille(&hv1_same), 1000);
        assert!(hv1.cosine_permille(&hv_other) < 250);
    }

    #[test]
    fn online_ternary_som_clusters_decks_and_flags_novel_screen_for_vlm() {
        let mut som = OnlineTernarySom::new(42);
        let combat_hv = TernaryHv10k::from_seed(0xABCD_0001);
        let novel_hv = TernaryHv10k::from_seed(0xDEAD_BEEF);

        assert!(som.pin_one_shot_prototype(5, combat_hv, "deck.w101_combat"));

        assert_eq!(
            som.classify_screen(&combat_hv, 600),
            SomRouteVerdict::MatchedDeck {
                node_index: 5,
                deck_id: String::from("deck.w101_combat"),
                cosine_permille: 1000,
            }
        );

        // Unseen screen stays below 600 permille -> wakes event-gated VLM!
        assert!(matches!(
            som.classify_screen(&novel_hv, 600),
            SomRouteVerdict::NovelScreenWakeVlm { .. }
        ));

        // Online Kohonen adaptation pulls BMU into confident recognition.
        for _ in 0..8 {
            let _ = som.observe_and_adapt(&novel_hv, 500, 125);
        }
        let (_, adapted_cos) = som.best_matching_unit(&novel_hv);
        assert!(adapted_cos >= 850);
    }

    #[test]
    fn count_min_sketch_4kib_tracks_heavy_hitters_and_decays_in_place() {
        assert_eq!(core::mem::size_of::<CountMinSketch4x256>(), 4096 + 8);
        let mut cms = CountMinSketch4x256::new();

        // First observation of rare transition = 1.
        assert_eq!(cms.observe(0xCAFE_0001), 1);

        // Heavy-hitter oscillation loop observed 50 times.
        for _ in 0..50 {
            let _ = cms.observe(0xBAAD_F00D);
        }
        assert!(cms.estimate(0xBAAD_F00D) >= 50);
        assert!(cms.estimate(0xCAFE_0001) <= 2);

        cms.halve_decay();
        assert!(cms.estimate(0xBAAD_F00D) >= 25 && cms.estimate(0xBAAD_F00D) <= 26);
    }
}
