#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `multi_radix_frame`: Sovereign Multi-Radix Shared State Frame & Patch-Aligned Visual Canvas
//! (`PROP-UI-STATE-01`, `PROP-ORGANELLE-01`, `PROP-RUST-UI-01`).
//!
//! # Architecture & Safety Invariants
//! 1. **Permissioned Bit-Planes (RO Truth vs. RW Utility Proposals):**
//!    - `ro_cells` (`64×64 = 4,096` `#[repr(C)]` `u16` `CellWord`s) are mutated *exclusively*
//!      through [`Ring0TruthWriter`], representing deterministic sensors, OS lease state, and
//!      verified telemetry.
//!    - Untrusted AI models/utilities receive [`AiUtilityFrameView`], which exposes `ro_cells` as
//!      an immutable slice (`&[u16; 4096]`) and restricts writes strictly to the 64 `rw_proposals`
//!      candidate slots (raising bits in `rw_dirty_mask` for deterministic gate validation).
//! 2. **Polymorphic Multi-Radix Encodings Over One Buffer:**
//!    - **Base 2 (`{0, 1}`):** `64 × u64` dirty/occupancy bitmasks (`1`-cycle `XOR + POPCNT`).
//!    - **Balanced Ternary (`{-1, 0, +1}`):** [`TernaryBitPlane64x64`] (`pos_words`, `neg_words`)
//!      supporting zero-multiply bitwise dot products (`&`, `^`, `count_ones`) for hazard/unknown/goal costmaps.
//!    - **Base 16 (`0..=15`):** Split `(2-bit category, 2-bit magnitude)` hex nibbles (4 per `u16`).
//!    - **Base 32 (`0..=31`):** 5-bit `(3-bit category × 2-bit size)` visual glyphs.
//!    - **Base 12 (`0..=11`):** `30°` compass heading sectors for domain navigation geometry.
//!    - **Base 36 (`0..9, A..Z`):** Zero-allocation human-readable compact IDs at the display edge.
//! 3. **ViT Patch-Aligned Spatial Canvas (Situational Awareness Without Pixel-Bit Smearing):**
//!    - Maps each logical cell `1:1` onto a `16×16` (`1024×1024`) or `14×14` (`896×896`) pixel
//!      patch grouped into 4 fixed spatial domain bands (`HypervisorAndLease`,
//!      `NavigationAndCostmap`, `SensorsAndMcpQueues`, `PlcAndCandidateProposals`), highlighting
//!      changed blocks with high-contrast borders and waking VLMs strictly on threshold deltas.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[
        crate::data_service::CallSpec {
            capability: "core.state.shared-frame",
            inputs: &["truth-writes"],
            outputs: &["ternary-planes", "utility-view"],
            subscribes: &[],
            publishes: &[],
        },
        crate::data_service::CallSpec {
            capability: "core.vision.grid-diff",
            inputs: &["bgra-frame-pair", "roi"],
            outputs: &["changed-cell-count"],
            subscribes: &[],
            publishes: &[],
        },
    ],
    calls: &[],
};

use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// Width and height (`64` cells) of the canonical Multi-Radix Spatial Grid.
pub const GRID_SIDE: usize = 64;

/// Total logical `CellWord` count (`64 × 64 = 4,096` cells).
pub const GRID_CELLS: usize = GRID_SIDE * GRID_SIDE;

/// Number of `u64` words covering all `4,096` cells (`4,096 / 64 = 64`).
pub const BITMASK_WORDS: usize = GRID_CELLS / 64;

/// Number of bounded Read-Write (`RW`) function/proposal slots exposed to AI utilities.
pub const RW_PROPOSAL_SLOTS: usize = 64;

/// Canonical ViT-16 patch width/height (`16 px` -> `1024×1024` canvas for `64×64` cells).
pub const VIT_PATCH_16: usize = 16;

/// Canonical ViT-14 patch width/height (`14 px` -> `896×896` canvas for `64×64` cells).
pub const VIT_PATCH_14: usize = 14;

/// Border thickness (`2 px`) drawn around dirty/changed ViT patches so VLMs spot regime shifts.
pub const DIRTY_PATCH_BORDER_PX: usize = 2;

/// Balanced-ternary value (`{-1, 0, +1}`) for hazard/unknown/clear spatial occupancy & polarity weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i8)]
pub enum Trit {
    /// Inhibitory / keep-out hazard (`-1`).
    Neg = -1,
    /// Neutral / unobserved / unknown (`0`).
    Zero = 0,
    /// Excitatory / verified clear / goal (`+1`).
    Pos = 1,
}

impl Trit {
    /// hot_path
    ///
    /// Encodes a [`Trit`] into a 2-bit code (`0b00 = Zero`, `0b01 = Pos`, `0b10 = Neg`).
    #[inline]
    #[must_use]
    pub const fn to_bits2(self) -> u16 {
        match self {
            Self::Zero => 0b00,
            Self::Pos => 0b01,
            Self::Neg => 0b10,
        }
    }

    /// hot_path
    ///
    /// Decodes a 2-bit code (`0b11` reserved -> `Zero`) back into a [`Trit`].
    #[inline]
    #[must_use]
    pub const fn from_bits2(bits: u16) -> Self {
        match bits & 0b11 {
            0b01 => Self::Pos,
            0b10 => Self::Neg,
            _ => Self::Zero,
        }
    }
}

/// 2-bit-plane `64×64` Balanced-Ternary grid supporting zero-multiply bitwise dot products.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TernaryBitPlane64x64 {
    /// Bit `1` where cell `(x, y)` is [`Trit::Pos`] (`+1`).
    pub pos_words: [u64; BITMASK_WORDS],
    /// Bit `1` where cell `(x, y)` is [`Trit::Neg`] (`-1`).
    pub neg_words: [u64; BITMASK_WORDS],
}

impl Default for TernaryBitPlane64x64 {
    fn default() -> Self {
        Self::new()
    }
}

impl TernaryBitPlane64x64 {
    /// Creates an all-[`Trit::Zero`] (`4,096` unknown/neutral cells) ternary plane on the stack.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pos_words: [0u64; BITMASK_WORDS],
            neg_words: [0u64; BITMASK_WORDS],
        }
    }

    /// hot_path
    ///
    /// Writes `trit` at `(gx, gy)` (`0..64`), maintaining mutual exclusion between `pos` and `neg`.
    #[inline]
    pub fn set(&mut self, gx: usize, gy: usize, trit: Trit) {
        if gx >= GRID_SIDE || gy >= GRID_SIDE {
            return;
        }
        let idx = gy * GRID_SIDE + gx;
        let word = idx >> 6;
        let bit = 1u64 << (idx & 63);
        match trit {
            Trit::Zero => {
                self.pos_words[word] &= !bit;
                self.neg_words[word] &= !bit;
            }
            Trit::Pos => {
                self.pos_words[word] |= bit;
                self.neg_words[word] &= !bit;
            }
            Trit::Neg => {
                self.pos_words[word] &= !bit;
                self.neg_words[word] |= bit;
            }
        }
    }

    /// hot_path
    ///
    /// Reads the [`Trit`] at `(gx, gy)` (`0..64`).
    #[inline]
    #[must_use]
    pub const fn get(&self, gx: usize, gy: usize) -> Trit {
        if gx >= GRID_SIDE || gy >= GRID_SIDE {
            return Trit::Zero;
        }
        let idx = gy * GRID_SIDE + gx;
        let word = idx >> 6;
        let bit = 1u64 << (idx & 63);
        if (self.pos_words[word] & bit) != 0 {
            Trit::Pos
        } else if (self.neg_words[word] & bit) != 0 {
            Trit::Neg
        } else {
            Trit::Zero
        }
    }

    /// hot_path
    ///
    /// Computes the exact inner product $\sum_i a_i b_i$ across all `4,096` trits using zero
    /// multiplications (`+1` where signs match, `-1` where signs oppose, `0` where either is `0`).
    #[inline]
    #[must_use]
    pub fn dot_zero_multiply(&self, other: &Self) -> i32 {
        let mut score = 0i32;
        let mut w = 0usize;
        while w < BITMASK_WORDS {
            let same_sign =
                (self.pos_words[w] & other.pos_words[w]) | (self.neg_words[w] & other.neg_words[w]);
            let opp_sign =
                (self.pos_words[w] & other.neg_words[w]) | (self.neg_words[w] & other.pos_words[w]);
            score += same_sign.count_ones() as i32;
            score -= opp_sign.count_ones() as i32;
            w += 1;
        }
        score
    }
}

/// Fixed spatial domain bands across the `64×64` Patch-Aligned Canvas (`16` rows × `64` cols each).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpatialCanvasZone {
    /// Rows `0..16`: OS input lease, UIPI/HDR flags, resource/budget health.
    HypervisorAndLease,
    /// Rows `16..32`: Balanced-ternary `-1/0/+1` costmap occupancy & Base-12 compass heading.
    NavigationAndCostmap,
    /// Rows `32..48`: Foveated sensor ROIs, Goertzel audio cues, and MCP/pipe queues.
    SensorsAndMcpQueues,
    /// Rows `48..64`: PLC ladder coils, watchdog states, and RW utility candidate proposals.
    PlcAndCandidateProposals,
}

impl SpatialCanvasZone {
    /// hot_path
    ///
    /// Resolves which spatial zone owns row `gy` (`0..64`).
    #[inline]
    #[must_use]
    pub const fn from_row(gy: usize) -> Self {
        if gy < 16 {
            Self::HypervisorAndLease
        } else if gy < 32 {
            Self::NavigationAndCostmap
        } else if gy < 48 {
            Self::SensorsAndMcpQueues
        } else {
            Self::PlcAndCandidateProposals
        }
    }
}

/// Polymorphic radix helpers over `CellWord` (`u16`) and display-edge identifiers.
pub struct MultiRadixCodec;

impl MultiRadixCodec {
    /// hot_path
    ///
    /// Base-16 split nibble: packs a 2-bit category (`0..=3`) and 2-bit magnitude (`0..=3`) into `0..=15`.
    #[inline]
    #[must_use]
    pub const fn encode_hex_split(category_2bit: u8, magnitude_2bit: u8) -> u8 {
        ((category_2bit & 0x03) << 2) | (magnitude_2bit & 0x03)
    }

    /// hot_path
    ///
    /// Unpacks a Base-16 split nibble into `(category_2bit, magnitude_2bit)`.
    #[inline]
    #[must_use]
    pub const fn decode_hex_split(nibble: u8) -> (u8, u8) {
        ((nibble >> 2) & 0x03, nibble & 0x03)
    }

    /// hot_path
    ///
    /// Base-32 visual glyph: packs a 3-bit category (`0..=7`) and 2-bit size (`0..=3`) into `0..=31`.
    #[inline]
    #[must_use]
    pub const fn encode_glyph32(category_3bit: u8, size_2bit: u8) -> u8 {
        ((category_3bit & 0x07) << 2) | (size_2bit & 0x03)
    }

    /// hot_path
    ///
    /// Unpacks a Base-32 visual glyph (`0..=31`) into `(category_3bit, size_2bit)`.
    #[inline]
    #[must_use]
    pub const fn decode_glyph32(glyph: u8) -> (u8, u8) {
        ((glyph >> 2) & 0x07, glyph & 0x03)
    }

    /// hot_path
    ///
    /// Base-12 (`30°` duodecimal sector): maps any finite compass heading in degrees onto `0..=11`.
    #[inline]
    #[must_use]
    pub fn heading_deg_to_sector12(heading_deg: f64) -> u8 {
        if !heading_deg.is_finite() {
            return 0;
        }
        let wrapped = heading_deg.rem_euclid(360.0);
        // Threshold rationale: 360° / 12 sectors = 30.0° per duodecimal compass sector.
        ((wrapped / 30.0) as u8).min(11)
    }

    /// hot_path
    ///
    /// Base-36 (`0-9, A-Z`) compact display-edge formatter writing into a caller-owned 7-byte stack buffer
    /// (`u32::MAX` = `"1Z141Z3"` fits in 7 ASCII chars, `0` heap allocations).
    #[inline]
    pub fn encode_base36_u32(mut value: u32, out: &mut [u8; 7]) -> &str {
        const DIGITS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        *out = *b"0000000";
        if value == 0 {
            // Safe ASCII slice of single '0' byte.
            return core::str::from_utf8(&out[6..7]).unwrap_or("0");
        }
        let mut cursor = 7usize;
        while value > 0 && cursor > 0 {
            cursor -= 1;
            out[cursor] = DIGITS[(value % 36) as usize];
            value /= 36;
        }
        core::str::from_utf8(&out[cursor..7]).unwrap_or("0")
    }
}

/// Zero-copy `#[repr(C)]` Single-Writer / Multiple-Reader Multi-Radix Shared State Frame.
///
/// Field ordering places 8-byte aligned `u64` counters and bitmasks ahead of `u16` cell arrays so
/// there is zero internal struct padding (`align_of == 8`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultiRadixStateFrame {
    /// Monotonic deterministic tick sequence number.
    tick_seq: u64,
    /// Base-2 dirty mask (`64` bits) flagging which `rw_proposals` slots an AI utility wrote.
    rw_dirty_mask: u64,
    /// Base-2 dirty mask (`4,096` bits) flagging which `ro_cells` changed since last clear.
    ro_dirty_words: [u64; BITMASK_WORDS],
    /// Ring-0/1 Read-Only (`RO`) truth cells (`64×64 = 4,096` `u16` `CellWord`s).
    ro_cells: [u16; GRID_CELLS],
    /// Bounded Read-Write (`RW`) function/proposal slots (`64` `u16` words) for untrusted utilities.
    rw_proposals: [u16; RW_PROPOSAL_SLOTS],
}

impl Default for MultiRadixStateFrame {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiRadixStateFrame {
    /// Creates a zeroed `MultiRadixStateFrame` (`0` dirty bits, `0` active proposals).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tick_seq: 0,
            rw_dirty_mask: 0,
            ro_dirty_words: [0u64; BITMASK_WORDS],
            ro_cells: [0u16; GRID_CELLS],
            rw_proposals: [0u16; RW_PROPOSAL_SLOTS],
        }
    }

    /// Returns the monotonic tick sequence of this frame.
    #[inline]
    #[must_use]
    pub const fn tick_seq(&self) -> u64 {
        self.tick_seq
    }

    /// Borrows the Ring-0/1 Read-Only (`RO`) truth cell array.
    #[inline]
    #[must_use]
    pub const fn ro_cells(&self) -> &[u16; GRID_CELLS] {
        &self.ro_cells
    }

    /// Borrows the Base-2 `RO` dirty bitmask words (`64 × u64 = 4,096` bits).
    #[inline]
    #[must_use]
    pub const fn ro_dirty_words(&self) -> &[u64; BITMASK_WORDS] {
        &self.ro_dirty_words
    }

    /// Returns the 64-bit mask of pending `RW` utility proposal slots.
    #[inline]
    #[must_use]
    pub const fn rw_dirty_mask(&self) -> u64 {
        self.rw_dirty_mask
    }

    /// Borrows the 64 `RW` candidate proposal slots.
    #[inline]
    #[must_use]
    pub const fn rw_proposals(&self) -> &[u16; RW_PROPOSAL_SLOTS] {
        &self.rw_proposals
    }

    /// hot_path
    ///
    /// Counts changed `RO` cells via 1-cycle `POPCNT` across all 64 dirty bitmask words.
    #[inline]
    #[must_use]
    pub fn popcnt_dirty_ro_cells(&self) -> u32 {
        let mut total = 0u32;
        let mut i = 0usize;
        while i < BITMASK_WORDS {
            total += self.ro_dirty_words[i].count_ones();
            i += 1;
        }
        total
    }

    /// hot_path
    ///
    /// Tests whether `(gx, gy)` is marked dirty in `ro_dirty_words`.
    #[inline]
    #[must_use]
    pub const fn is_ro_cell_dirty(&self, gx: usize, gy: usize) -> bool {
        if gx >= GRID_SIDE || gy >= GRID_SIDE {
            return false;
        }
        let idx = gy * GRID_SIDE + gx;
        (self.ro_dirty_words[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    /// Acquires the privileged Ring-0/1 [`Ring0TruthWriter`] permitted to update `ro_cells`
    /// and clear validated `rw_proposals`.
    pub fn truth_writer(&mut self) -> Ring0TruthWriter<'_> {
        Ring0TruthWriter { frame: self }
    }

    /// Acquires the restricted [`AiUtilityFrameView`] for untrusted models/specialists:
    /// `ro_cells` are strictly read-only, and writes are confined to `rw_proposals[0..64]`.
    pub fn utility_view(&mut self) -> AiUtilityFrameView<'_> {
        AiUtilityFrameView {
            ro_cells: &self.ro_cells,
            ro_dirty_words: &self.ro_dirty_words,
            rw_proposals: &mut self.rw_proposals,
            rw_dirty_mask: &mut self.rw_dirty_mask,
        }
    }
}

/// Privileged Ring-0/1 handle that owns deterministic ground-truth writes to `ro_cells`.
pub struct Ring0TruthWriter<'a> {
    frame: &'a mut MultiRadixStateFrame,
}

impl<'a> Ring0TruthWriter<'a> {
    /// hot_path
    ///
    /// Advances `tick_seq` and clears `ro_dirty_words` at the start of a new deterministic scan.
    #[inline]
    pub fn begin_tick(&mut self, tick_seq: u64) {
        self.frame.tick_seq = tick_seq;
        self.frame.ro_dirty_words = [0u64; BITMASK_WORDS];
    }

    /// hot_path
    ///
    /// Writes a `u16` `CellWord` into `ro_cells` at `(gx, gy)` and sets its `ro_dirty_words` bit
    /// iff the value changed.
    #[inline]
    pub fn write_ro_cell(&mut self, gx: usize, gy: usize, word: u16) {
        if gx >= GRID_SIDE || gy >= GRID_SIDE {
            return;
        }
        let idx = gy * GRID_SIDE + gx;
        if self.frame.ro_cells[idx] != word {
            self.frame.ro_cells[idx] = word;
            self.frame.ro_dirty_words[idx >> 6] |= 1u64 << (idx & 63);
        }
    }

    /// hot_path
    ///
    /// Drains and clears one pending `RW` proposal slot (`0..64`) for deterministic safety adjudication.
    #[inline]
    pub fn take_rw_proposal(&mut self, slot: usize) -> Option<u16> {
        if slot >= RW_PROPOSAL_SLOTS {
            return None;
        }
        let bit = 1u64 << slot;
        if (self.frame.rw_dirty_mask & bit) == 0 {
            return None;
        }
        self.frame.rw_dirty_mask &= !bit;
        let val = self.frame.rw_proposals[slot];
        self.frame.rw_proposals[slot] = 0;
        Some(val)
    }
}

/// Capability-restricted view handed to untrusted AI models/specialists:
/// `ro_cells` cannot be mutated; only `rw_proposals` candidate slots may be written.
pub struct AiUtilityFrameView<'a> {
    ro_cells: &'a [u16; GRID_CELLS],
    ro_dirty_words: &'a [u64; BITMASK_WORDS],
    rw_proposals: &'a mut [u16; RW_PROPOSAL_SLOTS],
    rw_dirty_mask: &'a mut u64,
}

impl<'a> AiUtilityFrameView<'a> {
    /// Read-only inspection of Ring-0/1 ground-truth `CellWord`s.
    #[inline]
    #[must_use]
    pub const fn ro_cells(&self) -> &[u16; GRID_CELLS] {
        self.ro_cells
    }

    /// Read-only inspection of Base-2 dirty bits on `ro_cells`.
    #[inline]
    #[must_use]
    pub const fn ro_dirty_words(&self) -> &[u64; BITMASK_WORDS] {
        self.ro_dirty_words
    }

    /// hot_path
    ///
    /// Writes a candidate proposal `u16` into `RW` slot `0..64`, raising its event bit in
    /// `rw_dirty_mask` for downstream deterministic safety validation.
    #[inline]
    pub fn propose_rw_slot(
        &mut self,
        slot: usize,
        candidate_word: u16,
    ) -> Result<(), &'static str> {
        if slot >= RW_PROPOSAL_SLOTS {
            return Err("rw_proposal_slot_out_of_bounds");
        }
        self.rw_proposals[slot] = candidate_word;
        *self.rw_dirty_mask |= 1u64 << slot;
        Ok(())
    }
}

/// hot_path
///
/// Event-gated VLM wakeup predicate: never wakes a VLM at 60 FPS; triggers strictly when
/// `dirty_ro_cells >= min_dirty_cells` (`> 0`) or an explicit low-rate heartbeat is due.
#[inline]
#[must_use]
pub const fn should_wake_vlm_on_canvas_delta(
    dirty_ro_cells: u32,
    min_dirty_cells: u32,
    heartbeat_due: bool,
) -> bool {
    let threshold = if min_dirty_cells == 0 {
        1
    } else {
        min_dirty_cells
    };
    dirty_ro_cells >= threshold || heartbeat_due
}

/// Projects `frame` onto a ViT patch-aligned RGBA8 buffer (`(64 * patch_px) × (64 * patch_px) × 4` bytes,
/// e.g. `patch_px = 16` -> `1024×1024`, `patch_px = 14` -> `896×896`) with zero heap allocation.
///
/// Changed `RO` cells receive a high-contrast `2px` cyan border (`#00E5FF`) and rows `63` with
/// pending `RW` proposals receive an amber border (`#F39C12`) so VLMs and operators spot cross-zone
/// correlations without pixel-bit smearing or OCR.
pub fn project_patch_aligned_rgba(
    frame: &MultiRadixStateFrame,
    patch_px: usize,
    out_rgba: &mut [u8],
) -> Result<usize, &'static str> {
    if patch_px < 4 {
        return Err("patch_px_must_be_at_least_4");
    }
    let side_px = GRID_SIDE.saturating_mul(patch_px);
    let required_bytes = side_px.saturating_mul(side_px).saturating_mul(4);
    if out_rgba.len() < required_bytes {
        return Err("out_rgba_buffer_too_small");
    }

    let border_px = DIRTY_PATCH_BORDER_PX.min(patch_px / 2);
    let rw_mask = frame.rw_dirty_mask();

    for gy in 0..GRID_SIDE {
        let zone = SpatialCanvasZone::from_row(gy);
        for gx in 0..GRID_SIDE {
            let word = frame.ro_cells()[gy * GRID_SIDE + gx];
            let ro_dirty = frame.is_ro_cell_dirty(gx, gy);
            let rw_pending = gy == GRID_SIDE - 1 && (rw_mask & (1u64 << gx)) != 0;
            let fill = cell_fill_rgba(zone, word);
            let border = if rw_pending {
                [0xF3, 0x9C, 0x12, 0xFF]
            } else if ro_dirty {
                [0x00, 0xE5, 0xFF, 0xFF]
            } else {
                fill
            };

            let base_y = gy * patch_px;
            let base_x = gx * patch_px;
            for py in 0..patch_px {
                let is_y_edge = py < border_px || py >= patch_px - border_px;
                let row_offset = ((base_y + py) * side_px + base_x) * 4;
                for px in 0..patch_px {
                    let is_edge = is_y_edge || px < border_px || px >= patch_px - border_px;
                    let color = if (ro_dirty || rw_pending) && is_edge {
                        border
                    } else {
                        fill
                    };
                    let idx = row_offset + px * 4;
                    out_rgba[idx] = color[0];
                    out_rgba[idx + 1] = color[1];
                    out_rgba[idx + 2] = color[2];
                    out_rgba[idx + 3] = color[3];
                }
            }
        }
    }

    Ok(side_px)
}

#[inline]
const fn cell_fill_rgba(zone: SpatialCanvasZone, word: u16) -> [u8; 4] {
    if word == 0 {
        return match zone {
            SpatialCanvasZone::HypervisorAndLease => [0x10, 0x16, 0x22, 0xFF],
            SpatialCanvasZone::NavigationAndCostmap => [0x12, 0x1E, 0x1A, 0xFF],
            SpatialCanvasZone::SensorsAndMcpQueues => [0x16, 0x16, 0x26, 0xFF],
            SpatialCanvasZone::PlcAndCandidateProposals => [0x1E, 0x16, 0x1E, 0xFF],
        };
    }
    match zone {
        SpatialCanvasZone::NavigationAndCostmap => match Trit::from_bits2(word) {
            Trit::Neg => [0xE7, 0x4C, 0x3C, 0xFF],
            Trit::Pos => [0x2E, 0xCC, 0x71, 0xFF],
            Trit::Zero => [0x5D, 0x6D, 0x7E, 0xFF],
        },
        _ => {
            let mag = (word & 0x000F) as u8;
            let cat = ((word >> 4) & 0x0007) as u8;
            let intensity = 60u8.saturating_add(mag.saturating_mul(12));
            [
                intensity.saturating_sub(cat.saturating_mul(14)),
                intensity,
                120u8.saturating_add(cat.saturating_mul(18)),
                0xFF,
            ]
        }
    }
}

/// Sentinel coordinate (`255`) indicating no `-1` hazard exists yet in [`SdfCell`].
pub const SDF_NO_HAZARD_COORD: u8 = 255;

/// `3×3` Cellular Automata (`CA`) grid managing temporal click-cooldown refractory decay (`-1 -> 0`)
/// and spatial target/popup border halos (`+1` expansion) over the `64×64` canvas (`0` heap).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaRefractoryGrid64x64 {
    /// Per-cell remaining refractory cooldown ticks (`> 0` forces `Trit::Neg` anti-double-click lock).
    pub cooldown_ticks: [u8; GRID_CELLS],
    /// Output Balanced-Ternary affordance plane (`-1` refractory/keep-out, `+1` target+halo, `0` neutral).
    pub affordance_plane: TernaryBitPlane64x64,
}

impl Default for CaRefractoryGrid64x64 {
    fn default() -> Self {
        Self::new()
    }
}

impl CaRefractoryGrid64x64 {
    /// Creates a zeroed `64×64` refractory & halo CA grid.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cooldown_ticks: [0u8; GRID_CELLS],
            affordance_plane: TernaryBitPlane64x64::new(),
        }
    }

    /// hot_path
    ///
    /// Stamps a `3×3` refractory click-cooldown neighborhood around `(gx, gy)` for `ticks` frames
    /// so Maelstrom physically cannot double-click a lagging UI button while waiting for its delta.
    pub fn stamp_click_refractory(&mut self, gx: usize, gy: usize, ticks: u8) {
        if gx >= GRID_SIDE || gy >= GRID_SIDE || ticks == 0 {
            return;
        }
        let y0 = gy.saturating_sub(1);
        let y1 = (gy + 1).min(GRID_SIDE - 1);
        let x0 = gx.saturating_sub(1);
        let x1 = (gx + 1).min(GRID_SIDE - 1);
        let mut y = y0;
        while y <= y1 {
            let mut x = x0;
            while x <= x1 {
                let idx = y * GRID_SIDE + x;
                if ticks > self.cooldown_ticks[idx] {
                    self.cooldown_ticks[idx] = ticks;
                }
                self.affordance_plane.set(x, y, Trit::Neg);
                x += 1;
            }
            y += 1;
        }
    }

    /// hot_path
    ///
    /// Runs one deterministic `3×3` Cellular Automata pass:
    /// 1. Decays every positive `cooldown_ticks` cell by `1` (`0` clears refractory lock).
    /// 2. Dilates `base_plane` [`Trit::Pos`] (`+1`) targets by `1` cell (`3×3` Moore halo) via
    ///    64-bit row word shifts (`1` `u64` per `64`-cell row!).
    /// 3. Enforces hard safety precedence: any `base_plane` [`Trit::Neg`] keep-out or active
    ///    refractory cell overrides `+1` halos with [`Trit::Neg`].
    pub fn step_3x3_ca(&mut self, base_plane: &TernaryBitPlane64x64) {
        // Since GRID_SIDE == 64, each row y (0..64) maps 1:1 to word y in pos_words / neg_words!
        let mut dilated_pos = [0u64; BITMASK_WORDS];
        let mut y = 0usize;
        while y < GRID_SIDE {
            let mut row_or = base_plane.pos_words[y];
            if y > 0 {
                row_or |= base_plane.pos_words[y - 1];
            }
            if y + 1 < GRID_SIDE {
                row_or |= base_plane.pos_words[y + 1];
            }
            dilated_pos[y] = row_or | (row_or << 1) | (row_or >> 1);
            y += 1;
        }

        let mut row = 0usize;
        while row < GRID_SIDE {
            let mut refractory_mask = 0u64;
            let base = row * GRID_SIDE;
            let mut col = 0usize;
            while col < GRID_SIDE {
                let c = self.cooldown_ticks[base + col];
                if c > 0 {
                    let next = c - 1;
                    self.cooldown_ticks[base + col] = next;
                    if next > 0 {
                        refractory_mask |= 1u64 << col;
                    }
                }
                col += 1;
            }
            let neg = base_plane.neg_words[row] | refractory_mask;
            let pos = dilated_pos[row] & !neg;
            self.affordance_plane.neg_words[row] = neg;
            self.affordance_plane.pos_words[row] = pos;
            row += 1;
        }
    }
}

/// Exact distance-squared and nearest-hazard coordinates for one cell of a `64×64` 2D SDF.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdfCell {
    /// Squared Euclidean grid distance (`dx² + dy²`) to nearest [`Trit::Neg`] hazard (`u16::MAX` if none).
    pub dist_sq: u16,
    /// Column (`0..64`, or [`SDF_NO_HAZARD_COORD`]) of the closest [`Trit::Neg`] cell.
    pub nearest_hazard_gx: u8,
    /// Row (`0..64`, or [`SDF_NO_HAZARD_COORD`]) of the closest [`Trit::Neg`] cell.
    pub nearest_hazard_gy: u8,
}

impl Default for SdfCell {
    fn default() -> Self {
        Self::unseeded()
    }
}

impl SdfCell {
    /// Unseeded sentinel cell (`dist_sq = u16::MAX`).
    #[must_use]
    pub const fn unseeded() -> Self {
        Self {
            dist_sq: u16::MAX,
            nearest_hazard_gx: SDF_NO_HAZARD_COORD,
            nearest_hazard_gy: SDF_NO_HAZARD_COORD,
        }
    }
}

/// hot_path
///
/// Computes a `64×64` 2D Signed Distance Field over [`Trit::Neg`] keep-out/refractory hazards using
/// Jump Flooding (`JFA+1`: steps `32, 16, 8, 4, 2, 1, 1`) with zero heap allocations.
/// Returns the total number of seeded hazard cells.
pub fn compute_jump_flood_sdf_64x64(
    hazards: &TernaryBitPlane64x64,
    out_sdf: &mut [SdfCell; GRID_CELLS],
) -> u16 {
    let mut seed_count = 0u16;
    let mut gy = 0usize;
    while gy < GRID_SIDE {
        let neg_row = hazards.neg_words[gy];
        let mut gx = 0usize;
        while gx < GRID_SIDE {
            let idx = gy * GRID_SIDE + gx;
            if (neg_row & (1u64 << gx)) != 0 {
                out_sdf[idx] = SdfCell {
                    dist_sq: 0,
                    nearest_hazard_gx: gx as u8,
                    nearest_hazard_gy: gy as u8,
                };
                seed_count += 1;
            } else {
                out_sdf[idx] = SdfCell::unseeded();
            }
            gx += 1;
        }
        gy += 1;
    }

    if seed_count == 0 {
        return 0;
    }

    const STEPS: [isize; 7] = [32, 16, 8, 4, 2, 1, 1];
    let mut s_idx = 0usize;
    while s_idx < STEPS.len() {
        let step = STEPS[s_idx];
        let mut y = 0isize;
        while y < GRID_SIDE as isize {
            let mut x = 0isize;
            while x < GRID_SIDE as isize {
                let idx = (y as usize) * GRID_SIDE + (x as usize);
                let mut best = out_sdf[idx];
                let mut dy = -step;
                while dy <= step {
                    let ny = y + dy;
                    if ny >= 0 && ny < GRID_SIDE as isize {
                        let mut dx = -step;
                        while dx <= step {
                            let nx = x + dx;
                            if (dx != 0 || dy != 0) && nx >= 0 && nx < GRID_SIDE as isize {
                                let ncell = out_sdf[(ny as usize) * GRID_SIDE + (nx as usize)];
                                if ncell.nearest_hazard_gx != SDF_NO_HAZARD_COORD {
                                    let hx = isize::from(ncell.nearest_hazard_gx);
                                    let hy = isize::from(ncell.nearest_hazard_gy);
                                    let ddx = x - hx;
                                    let ddy = y - hy;
                                    let d2 = (ddx * ddx + ddy * ddy) as u16;
                                    if d2 < best.dist_sq {
                                        best = SdfCell {
                                            dist_sq: d2,
                                            nearest_hazard_gx: ncell.nearest_hazard_gx,
                                            nearest_hazard_gy: ncell.nearest_hazard_gy,
                                        };
                                    }
                                }
                            }
                            dx += step;
                        }
                    }
                    dy += step;
                }
                out_sdf[idx] = best;
                x += 1;
            }
            y += 1;
        }
        s_idx += 1;
    }

    seed_count
}

/// hot_path
///
/// Queries `sdf` in `O(1)` at `(gx, gy)` (`0..64`), returning `(dist_sq, escape_dx, escape_dy)`
/// pointing strictly *away* from the nearest `-1` UI/world hazard for reactive cursor/path dodging.
#[inline]
#[must_use]
pub const fn sdf_escape_vector(
    sdf: &[SdfCell; GRID_CELLS],
    gx: usize,
    gy: usize,
) -> (u16, i16, i16) {
    if gx >= GRID_SIDE || gy >= GRID_SIDE {
        return (u16::MAX, 0, 0);
    }
    let cell = sdf[gy * GRID_SIDE + gx];
    if cell.nearest_hazard_gx == SDF_NO_HAZARD_COORD {
        return (u16::MAX, 0, 0);
    }
    let dx = (gx as i16) - (cell.nearest_hazard_gx as i16);
    let dy = (gy as i16) - (cell.nearest_hazard_gy as i16);
    (cell.dist_sq, dx, dy)
}

/// Coarse `4×4` (`16`-quadrant) multi-scale 2D Haar wavelet detail-energy summary over `64×64`
/// `ro_cells` so event-gated VLMs inspect high-detail tiles without scanning uniform regions.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HaarWaveletSummary16 {
    /// Accumulated `|LH| + |HL| + |HH|` Haar detail energy for each `16×16`-cell macro-quadrant.
    pub tile_detail_energy: [u32; 16],
    /// Index (`0..16`) of the macro-quadrant with peak wavelet detail energy.
    pub peak_tile_index: u8,
    /// Count of macro-quadrants whose detail energy met or exceeded `energy_floor`.
    pub active_tiles_above_floor: u8,
    /// Explicit alignment padding (`0`).
    pub reserved: [u8; 2],
}

/// hot_path
///
/// Computes two-scale integer 2D Haar wavelet detail energy (`2×2` fine + `4×4` mid-band) across
/// the `16` macro-quadrants (`4×4` layout, each `16×16` cells) of `ro_cells` with zero allocations.
#[must_use]
pub fn compute_haar_wavelet_energy_64x64(
    ro_cells: &[u16; GRID_CELLS],
    energy_floor: u32,
) -> HaarWaveletSummary16 {
    let mut energies = [0u32; 16];
    let mut ty = 0usize;
    while ty < 4 {
        let mut tx = 0usize;
        while tx < 4 {
            let mut tile_e = 0u32;
            let base_y = ty * 16;
            let base_x = tx * 16;
            // Level-1 (2x2 Haar detail) + Level-2 (4x4 pooled Haar detail) inside 16x16 quadrant
            let mut by = 0usize;
            while by < 16 {
                let mut bx = 0usize;
                while bx < 16 {
                    let mut ll_2x2 = [0i32; 4];
                    let mut sy = 0usize;
                    while sy < 2 {
                        let mut sx = 0usize;
                        while sx < 2 {
                            let y = base_y + by + sy * 2;
                            let x = base_x + bx + sx * 2;
                            let a = i32::from(ro_cells[y * GRID_SIDE + x]);
                            let b = i32::from(ro_cells[y * GRID_SIDE + x + 1]);
                            let c = i32::from(ro_cells[(y + 1) * GRID_SIDE + x]);
                            let d = i32::from(ro_cells[(y + 1) * GRID_SIDE + x + 1]);
                            let lh = (a + c) - (b + d);
                            let hl = (a + b) - (c + d);
                            let hh = (a + d) - (b + c);
                            tile_e = tile_e.saturating_add(
                                lh.unsigned_abs()
                                    .saturating_add(hl.unsigned_abs())
                                    .saturating_add(hh.unsigned_abs()),
                            );
                            ll_2x2[sy * 2 + sx] = (a + b + c + d) >> 2;
                            sx += 1;
                        }
                        sy += 1;
                    }
                    let lh2 = (ll_2x2[0] + ll_2x2[2]) - (ll_2x2[1] + ll_2x2[3]);
                    let hl2 = (ll_2x2[0] + ll_2x2[1]) - (ll_2x2[2] + ll_2x2[3]);
                    let hh2 = (ll_2x2[0] + ll_2x2[3]) - (ll_2x2[1] + ll_2x2[2]);
                    tile_e = tile_e.saturating_add(
                        lh2.unsigned_abs()
                            .saturating_add(hl2.unsigned_abs())
                            .saturating_add(hh2.unsigned_abs()),
                    );
                    bx += 4;
                }
                by += 4;
            }
            energies[ty * 4 + tx] = tile_e;
            tx += 1;
        }
        ty += 1;
    }

    let mut peak_idx = 0u8;
    let mut peak_val = 0u32;
    let mut active = 0u8;
    let mut i = 0usize;
    while i < 16 {
        if energies[i] > peak_val {
            peak_val = energies[i];
            peak_idx = i as u8;
        }
        if energies[i] >= energy_floor && energies[i] > 0 {
            active += 1;
        }
        i += 1;
    }

    HaarWaveletSummary16 {
        tile_detail_energy: energies,
        peak_tile_index: peak_idx,
        active_tiles_above_floor: active,
        reserved: [0; 2],
    }
}

/// Rectangular region in `64×64` multi-radix cell coordinates (`0..=64`, half-open `[x0, x1) × [y0, y1)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridRoiRect {
    /// Left inclusive column (`0..64`).
    pub x0: u8,
    /// Top inclusive row (`0..64`).
    pub y0: u8,
    /// Right exclusive column (`1..=64`, must satisfy `x0 < x1`).
    pub x1: u8,
    /// Bottom exclusive row (`1..=64`, must satisfy `y0 < y1`).
    pub y1: u8,
}

impl GridRoiRect {
    /// Returns `true` iff this cell rectangle is non-empty and within `0..=64`.
    #[inline]
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.x0 < self.x1
            && self.y0 < self.y1
            && (self.x1 as usize) <= GRID_SIDE
            && (self.y1 as usize) <= GRID_SIDE
    }
}

/// hot_path
///
/// Projects an arbitrary full-resolution BGRA8 frame (`width × height`) onto a `64×64` `u16`
/// Rec.601 luma grid (`0..=255`) using integer area sampling with zero heap allocations.
///
/// Fails closed if `width == 0`, `height == 0`, dimensions overflow, or `bgra.len() != width * height * 4`.
pub fn project_bgra_to_64x64_luma(
    bgra: &[u8],
    width: u32,
    height: u32,
    out_cells: &mut [u16; GRID_CELLS],
) -> Result<(), &'static str> {
    if width == 0 || height == 0 {
        return Err("bgra dimensions must be non-zero");
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or("bgra dimensions overflow")?;
    if bgra.len() != expected {
        return Err("bgra slice length does not match width*height*4");
    }

    let w = width as usize;
    let h = height as usize;
    let mut gy = 0usize;
    while gy < GRID_SIDE {
        let y0 = (gy * h) / GRID_SIDE;
        let y1 = (((gy + 1) * h) / GRID_SIDE).max(y0 + 1).min(h);
        let mut gx = 0usize;
        while gx < GRID_SIDE {
            let x0 = (gx * w) / GRID_SIDE;
            let x1 = (((gx + 1) * w) / GRID_SIDE).max(x0 + 1).min(w);
            let mut sum_luma: u64 = 0;
            let mut count: u64 = 0;
            let mut y = y0;
            while y < y1 {
                let row_base = y * w * 4;
                let mut x = x0;
                while x < x1 {
                    let idx = row_base + x * 4;
                    let b = u64::from(bgra[idx]);
                    let g = u64::from(bgra[idx + 1]);
                    let r = u64::from(bgra[idx + 2]);
                    // Rec.601 integer luma projection in 0..=255.
                    sum_luma += (299 * r + 587 * g + 114 * b) / 1000;
                    count += 1;
                    x += 1;
                }
                y += 1;
            }
            out_cells[gy * GRID_SIDE + gx] = if count > 0 {
                (sum_luma / count) as u16
            } else {
                0
            };
            gx += 1;
        }
        gy += 1;
    }
    Ok(())
}

/// hot_path
///
/// Compares `prev` and `next` `64×64` grids inside `roi`, returning
/// `(changed_cells, total_abs_delta)` where a cell counts as changed iff
/// `|next - prev| >= cell_delta_threshold`. Returns `(0, 0)` on invalid `roi`.
#[must_use]
pub fn diff_grid_roi_cells(
    prev: &[u16; GRID_CELLS],
    next: &[u16; GRID_CELLS],
    roi: GridRoiRect,
    cell_delta_threshold: u16,
) -> (u16, u64) {
    if !roi.is_valid() {
        return (0, 0);
    }
    let mut changed = 0u16;
    let mut total_delta = 0u64;
    let mut y = roi.y0 as usize;
    while y < roi.y1 as usize {
        let row = y * GRID_SIDE;
        let mut x = roi.x0 as usize;
        while x < roi.x1 as usize {
            let d = prev[row + x].abs_diff(next[row + x]);
            if d >= cell_delta_threshold {
                changed = changed.saturating_add(1);
            }
            total_delta = total_delta.saturating_add(u64::from(d));
            x += 1;
        }
        y += 1;
    }
    (changed, total_delta)
}

/// Simultaneous, orthogonal hand/selection/target-prompt/recipient observation state.
///
/// Keeps all four facts independent so simultaneous UI states (e.g. a selected card plus an
/// active "choose a friendly target" prompt while the recipient is still unknown) are never
/// collapsed into a mutually exclusive phase and unknown recipients are never fabricated.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SimultaneousHandTargetState {
    /// Currently hovered card title, if observed (`None` when unknown/not hovered).
    pub hovered_card_title: Option<String>,
    /// Currently selected card title, if observed (`None` when unknown/not selected).
    pub selected_card_title: Option<String>,
    /// Active target-selection prompt text, if observed (`None` when not prompting).
    pub awaiting_target_prompt: Option<String>,
    /// Independently confirmed spell recipient, if observed (`None` while target is unknown).
    pub confirmed_recipient: Option<String>,
}

/// Configuration for [`MultiRadixHandTriggerGate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiRadixHandGateConfig {
    /// `64×64` grid ROI covering the combat card hand / hover / selection band.
    pub hand_roi: GridRoiRect,
    /// `64×64` grid ROI covering the target-selection prompt / recipient banner band.
    pub prompt_roi: GridRoiRect,
    /// Per-cell absolute luma delta required to mark a cell dirty (`0..=255`).
    pub cell_delta_threshold: u16,
    /// Minimum dirty cells inside an ROI to trigger a full-resolution OCR/title read.
    pub min_changed_cells: u16,
    /// Wavelet detail energy floor passed to [`compute_haar_wavelet_energy_64x64`].
    pub haar_energy_floor: u32,
}

impl Default for MultiRadixHandGateConfig {
    fn default() -> Self {
        Self {
            // Default lower-center hand band and upper-center prompt band in 64x64 grid space
            // (must be calibrated per workspace/recording; never treated as verified coordinates).
            hand_roi: GridRoiRect {
                x0: 10,
                y0: 36,
                x1: 54,
                y1: 60,
            },
            prompt_roi: GridRoiRect {
                x0: 14,
                y0: 8,
                x1: 50,
                y1: 24,
            },
            cell_delta_threshold: 8,
            min_changed_cells: 4,
            haar_energy_floor: 64,
        }
    }
}

/// Output of one [`MultiRadixHandTriggerGate::evaluate_frame_bgra`] call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiRadixGateDecision {
    /// `true` when the projected `64×64` frame is identical to the previous frame (`0` delta).
    pub duplicate_frame: bool,
    /// `true` when the caller should execute a full-resolution card-title/hover/selection read.
    pub trigger_card_title_read: bool,
    /// `true` when the caller should execute a full-resolution target-prompt/recipient read.
    pub trigger_target_prompt_read: bool,
    /// Cells inside `hand_roi` that differ from the band at its last read trigger.
    pub hand_changed_cells: u16,
    /// Cells inside `prompt_roi` that differ from the band at its last read trigger.
    pub prompt_changed_cells: u16,
    /// Peak `4×4` macro-quadrant Haar detail tile index (`0..16`).
    pub haar_peak_tile: u8,
}

/// Event-gated `64×64` multi-radix hand/prompt change detector that skips duplicate frames and
/// triggers full-resolution card-title and target-prompt reads strictly on band changes.
///
/// Read-only perception gate: owns zero input or actuation authority.
#[derive(Debug, Clone)]
pub struct MultiRadixHandTriggerGate {
    config: MultiRadixHandGateConfig,
    prev_cells: [u16; GRID_CELLS],
    /// The hand band as it was at its last read trigger. Comparing against this, not the previous
    /// frame, lets a fade slower than the per-cell threshold still add up to a read.
    hand_read_cells: [u16; GRID_CELLS],
    /// The prompt band as it was at its last read trigger.
    prompt_read_cells: [u16; GRID_CELLS],
    initialized: bool,
    frames_seen: u64,
    duplicates_skipped: u64,
    state: SimultaneousHandTargetState,
}

impl MultiRadixHandTriggerGate {
    /// Creates a new gate after validating `config` ROIs fail-closed.
    pub fn new(config: MultiRadixHandGateConfig) -> Result<Self, &'static str> {
        if !config.hand_roi.is_valid() {
            return Err("invalid hand_roi in MultiRadixHandGateConfig");
        }
        if !config.prompt_roi.is_valid() {
            return Err("invalid prompt_roi in MultiRadixHandGateConfig");
        }
        if config.min_changed_cells == 0 {
            return Err("min_changed_cells must be >= 1");
        }
        Ok(Self {
            config,
            prev_cells: [0u16; GRID_CELLS],
            hand_read_cells: [0u16; GRID_CELLS],
            prompt_read_cells: [0u16; GRID_CELLS],
            initialized: false,
            frames_seen: 0,
            duplicates_skipped: 0,
            state: SimultaneousHandTargetState::default(),
        })
    }

    /// Evaluates one full-resolution BGRA8 frame: duplicates against the previous `64×64`
    /// projection, band changes against each band's last read.
    ///
    /// Skips duplicate frames (`duplicate_frame == true` with both triggers `false`) so repeated
    /// frames incur zero downstream OCR latency.
    pub fn evaluate_frame_bgra(
        &mut self,
        bgra: &[u8],
        width: u32,
        height: u32,
    ) -> Result<MultiRadixGateDecision, &'static str> {
        let mut next_cells = [0u16; GRID_CELLS];
        project_bgra_to_64x64_luma(bgra, width, height, &mut next_cells)?;
        self.frames_seen = self.frames_seen.saturating_add(1);

        let haar = compute_haar_wavelet_energy_64x64(&next_cells, self.config.haar_energy_floor);
        if !self.initialized {
            self.prev_cells = next_cells;
            self.hand_read_cells = next_cells;
            self.prompt_read_cells = next_cells;
            self.initialized = true;
            return Ok(MultiRadixGateDecision {
                duplicate_frame: false,
                trigger_card_title_read: true,
                trigger_target_prompt_read: true,
                hand_changed_cells: 0,
                prompt_changed_cells: 0,
                haar_peak_tile: haar.peak_tile_index,
            });
        }

        let whole = GridRoiRect {
            x0: 0,
            y0: 0,
            x1: GRID_SIDE as u8,
            y1: GRID_SIDE as u8,
        };
        let (_, total_whole_delta) = diff_grid_roi_cells(&self.prev_cells, &next_cells, whole, 1);
        if total_whole_delta == 0 {
            self.duplicates_skipped = self.duplicates_skipped.saturating_add(1);
            return Ok(MultiRadixGateDecision {
                duplicate_frame: true,
                trigger_card_title_read: false,
                trigger_target_prompt_read: false,
                hand_changed_cells: 0,
                prompt_changed_cells: 0,
                haar_peak_tile: haar.peak_tile_index,
            });
        }

        let (hand_changed, _) = diff_grid_roi_cells(
            &self.hand_read_cells,
            &next_cells,
            self.config.hand_roi,
            self.config.cell_delta_threshold,
        );
        let (prompt_changed, _) = diff_grid_roi_cells(
            &self.prompt_read_cells,
            &next_cells,
            self.config.prompt_roi,
            self.config.cell_delta_threshold,
        );
        self.prev_cells = next_cells;
        let read_hand = hand_changed >= self.config.min_changed_cells;
        let read_prompt = prompt_changed >= self.config.min_changed_cells;
        if read_hand {
            self.hand_read_cells = next_cells;
        }
        if read_prompt {
            self.prompt_read_cells = next_cells;
        }

        Ok(MultiRadixGateDecision {
            duplicate_frame: false,
            trigger_card_title_read: read_hand,
            trigger_target_prompt_read: read_prompt,
            hand_changed_cells: hand_changed,
            prompt_changed_cells: prompt_changed,
            haar_peak_tile: haar.peak_tile_index,
        })
    }

    /// Updates orthogonal hover/selection/prompt/recipient facts from full-resolution reads.
    /// Blank or whitespace-only strings are normalized to `None` (unknown) fail-closed.
    pub fn apply_full_res_reads(
        &mut self,
        hovered_card_title: Option<&str>,
        selected_card_title: Option<&str>,
        awaiting_target_prompt: Option<&str>,
        confirmed_recipient: Option<&str>,
    ) {
        let norm = |opt: Option<&str>| {
            opt.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        };
        self.state = SimultaneousHandTargetState {
            hovered_card_title: norm(hovered_card_title),
            selected_card_title: norm(selected_card_title),
            awaiting_target_prompt: norm(awaiting_target_prompt),
            confirmed_recipient: norm(confirmed_recipient),
        };
    }

    /// Current simultaneous hover/selection/prompt/recipient state.
    #[must_use]
    pub fn state(&self) -> &SimultaneousHandTargetState {
        &self.state
    }

    /// Total frames evaluated by this gate.
    #[must_use]
    pub const fn frames_seen(&self) -> u64 {
        self.frames_seen
    }

    /// Total duplicate frames skipped with zero full-res OCR triggers.
    #[must_use]
    pub const fn duplicates_skipped(&self) -> u64 {
        self.duplicates_skipped
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// Formal proof: `AiUtilityFrameView::propose_rw_slot` for any symbolic slot/value
    /// can never mutate `RO` cell memory or the `RO` dirty bitmask.
    #[kani::proof]
    fn prove_ai_utility_view_cannot_mutate_ro_truth() {
        let mut frame = MultiRadixStateFrame::new();
        let gx: usize = kani::any();
        let gy: usize = kani::any();
        let word: u16 = kani::any();
        kani::assume(gx < GRID_SIDE && gy < GRID_SIDE);
        frame.truth_writer().write_ro_cell(gx, gy, word);

        let before_cell = frame.ro_cells[gy * GRID_SIDE + gx];
        let before_dirty = frame.popcnt_dirty_ro_cells();

        let slot: usize = kani::any();
        let val: u16 = kani::any();
        let _ = frame.utility_view().propose_rw_slot(slot, val);

        assert_eq!(frame.ro_cells[gy * GRID_SIDE + gx], before_cell);
        assert_eq!(frame.popcnt_dirty_ro_cells(), before_dirty);
    }
}

/// Contract of `core.vision.grid-diff`: project two BGRA frames onto the 64x64 luma grid and count
/// the cells inside a region that changed by at least a threshold.
pub struct DiffGrids;

/// Two same-sized BGRA frames and how to compare them.
pub struct GridDiffQuery<'a> {
    /// Earlier frame, tightly packed BGRA.
    pub before: &'a [u8],
    /// Later frame, tightly packed BGRA.
    pub after: &'a [u8],
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Region of the 64x64 grid to compare.
    pub roi: GridRoiRect,
    /// Smallest per-cell luma change that counts as changed.
    pub cell_delta_threshold: u16,
}

impl crate::data_service::Capability for DiffGrids {
    const ID: &'static str = "core.vision.grid-diff";
    type Request<'a> = GridDiffQuery<'a>;
    /// `(changed_cells, total_abs_delta)`, or why a frame was refused.
    type Response = Result<(u16, u64), &'static str>;
}

/// Answers [`DiffGrids`] with [`project_bgra_to_64x64_luma`] and [`diff_grid_roi_cells`].
pub struct GridDiffer;

impl crate::data_service::CapabilityProvider<DiffGrids> for GridDiffer {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, q: GridDiffQuery<'_>) -> Result<(u16, u64), &'static str> {
        let mut a = alloc::boxed::Box::new([0u16; GRID_CELLS]);
        let mut b = alloc::boxed::Box::new([0u16; GRID_CELLS]);
        project_bgra_to_64x64_luma(q.before, q.width, q.height, &mut a)?;
        project_bgra_to_64x64_luma(q.after, q.width, q.height, &mut b)?;
        if !q.roi.is_valid() {
            return Err("roi is empty or outside the 64x64 grid");
        }
        Ok(diff_grid_roi_cells(&a, &b, q.roi, q.cell_delta_threshold))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repr_c_layout_and_ro_rw_permission_planes_enforce_truth_boundary() {
        assert_eq!(core::mem::align_of::<MultiRadixStateFrame>(), 8);
        assert_eq!(
            core::mem::size_of::<MultiRadixStateFrame>(),
            8 + 8 + (64 * 8) + (4096 * 2) + (64 * 2)
        );

        let mut frame = MultiRadixStateFrame::new();
        {
            let mut truth = frame.truth_writer();
            truth.begin_tick(1);
            truth.write_ro_cell(3, 18, Trit::Pos.to_bits2());
            truth.write_ro_cell(4, 18, Trit::Neg.to_bits2());
        }
        assert_eq!(frame.popcnt_dirty_ro_cells(), 2);
        assert!(frame.is_ro_cell_dirty(3, 18));

        // Untrusted utility view can read RO cells and write bounded RW proposals, never RO truth.
        {
            let mut util = frame.utility_view();
            assert_eq!(util.ro_cells()[18 * GRID_SIDE + 3], Trit::Pos.to_bits2());
            assert!(util.propose_rw_slot(5, 0x00A4).is_ok());
            assert!(util.propose_rw_slot(64, 1).is_err());
        }
        assert_eq!(frame.rw_dirty_mask(), 1u64 << 5);

        let taken = frame.truth_writer().take_rw_proposal(5);
        assert_eq!(taken, Some(0x00A4));
        assert_eq!(frame.rw_dirty_mask(), 0);
    }

    #[test]
    fn balanced_ternary_zero_multiply_dot_and_multi_radix_codecs_roundtrip() {
        let mut costmap = TernaryBitPlane64x64::new();
        let mut policy = TernaryBitPlane64x64::new();
        costmap.set(1, 1, Trit::Pos);
        costmap.set(2, 1, Trit::Neg);
        costmap.set(3, 1, Trit::Pos);

        policy.set(1, 1, Trit::Pos); // +1 * +1 = +1
        policy.set(2, 1, Trit::Pos); // -1 * +1 = -1
        policy.set(3, 1, Trit::Neg); // +1 * -1 = -1
        assert_eq!(costmap.dot_zero_multiply(&policy), -1);

        let hex = MultiRadixCodec::encode_hex_split(2, 3);
        assert_eq!(MultiRadixCodec::decode_hex_split(hex), (2, 3));

        let g32 = MultiRadixCodec::encode_glyph32(6, 2);
        assert_eq!(MultiRadixCodec::decode_glyph32(g32), (6, 2));

        assert_eq!(MultiRadixCodec::heading_deg_to_sector12(0.0), 0);
        assert_eq!(MultiRadixCodec::heading_deg_to_sector12(95.0), 3);
        assert_eq!(MultiRadixCodec::heading_deg_to_sector12(-15.0), 11);

        let mut buf = [0u8; 7];
        assert_eq!(MultiRadixCodec::encode_base36_u32(0, &mut buf), "0");
        assert_eq!(MultiRadixCodec::encode_base36_u32(35, &mut buf), "Z");
        assert_eq!(MultiRadixCodec::encode_base36_u32(1295, &mut buf), "ZZ");
    }

    #[test]
    fn patch_aligned_vit_canvas_projects_borders_and_event_gates_vlm_wakeups() {
        let mut frame = MultiRadixStateFrame::new();
        frame.truth_writer().begin_tick(7);
        frame
            .truth_writer()
            .write_ro_cell(0, 20, Trit::Neg.to_bits2());

        assert!(!should_wake_vlm_on_canvas_delta(
            frame.popcnt_dirty_ro_cells(),
            4,
            false
        ));
        assert!(should_wake_vlm_on_canvas_delta(
            frame.popcnt_dirty_ro_cells(),
            1,
            false
        ));

        let side = GRID_SIDE * VIT_PATCH_14;
        let mut rgba = alloc::vec![0u8; side * side * 4];
        let rendered_side =
            project_patch_aligned_rgba(&frame, VIT_PATCH_14, &mut rgba).expect("render 896x896");
        assert_eq!(rendered_side, 896);

        // Top-left pixel of dirty patch (0, 20) has high-contrast cyan border (#00E5FF),
        // while interior pixel (7, 20*14 + 7) has hazard red fill (#E74C3C).
        let border_idx = ((20 * VIT_PATCH_14) * side) * 4;
        assert_eq!(&rgba[border_idx..border_idx + 4], &[0x00, 0xE5, 0xFF, 0xFF]);
        let center_idx = ((20 * VIT_PATCH_14 + 7) * side + 7) * 4;
        assert_eq!(&rgba[center_idx..center_idx + 4], &[0xE7, 0x4C, 0x3C, 0xFF]);
    }

    #[test]
    fn ca_refractory_decay_jump_flood_sdf_and_haar_wavelet_zoom_work_zero_alloc() {
        let mut base = TernaryBitPlane64x64::new();
        base.set(20, 20, Trit::Pos); // Clickable button target
        base.set(10, 10, Trit::Neg); // Destructive Delete/Crown-Shop keep-out

        let mut ca = CaRefractoryGrid64x64::new();
        // Stamp 2-tick anti-double-click cooldown on (30, 30):
        // after 1st step_3x3_ca -> 1 (still Neg); after 2nd step_3x3_ca -> 0 (released!).
        ca.stamp_click_refractory(30, 30, 2);

        ca.step_3x3_ca(&base);
        // 3x3 halo around (20, 20) became +1, while (30, 30) stays -1 refractory!
        assert_eq!(ca.affordance_plane.get(21, 21), Trit::Pos);
        assert_eq!(ca.affordance_plane.get(30, 30), Trit::Neg);

        // Compute Jump-Flooding SDF over combined hazards (10,10) and refractory (29..=31, 29..=31)
        let mut sdf = [SdfCell::unseeded(); GRID_CELLS];
        let seeds = compute_jump_flood_sdf_64x64(&ca.affordance_plane, &mut sdf);
        assert_eq!(seeds, 1 + 9);

        // Query at (13, 14): nearest hazard is (10, 10) -> dx = +3, dy = +4, dist_sq = 25!
        let (d2, edx, edy) = sdf_escape_vector(&sdf, 13, 14);
        assert_eq!((d2, edx, edy), (25, 3, 4));

        // Second CA tick clears the 2-tick refractory lock at (30, 30).
        ca.step_3x3_ca(&base);
        assert_eq!(ca.affordance_plane.get(30, 30), Trit::Zero);

        // Haar wavelet energy isolates quadrant (tx=2, ty=1 -> index 6) when a sharp detail edge appears.
        let mut frame = MultiRadixStateFrame::new();
        frame.truth_writer().begin_tick(2);
        frame.truth_writer().write_ro_cell(34, 18, 0x0FF0);
        let haar = compute_haar_wavelet_energy_64x64(frame.ro_cells(), 100);
        assert_eq!(haar.peak_tile_index, 6);
        assert_eq!(haar.active_tiles_above_floor, 1);
    }

    #[test]
    fn multi_radix_hand_gate_skips_duplicates_isolates_bands_and_keeps_simultaneous_facts() {
        let mut gate = MultiRadixHandTriggerGate::new(MultiRadixHandGateConfig::default())
            .expect("valid default config");
        let (w, h) = (128u32, 128u32);
        let mut frame = vec![30u8; (w * h * 4) as usize];
        for px in frame.chunks_exact_mut(4) {
            px[3] = 255;
        }

        // 1. First frame initializes and requests both full-res reads.
        let d1 = gate.evaluate_frame_bgra(&frame, w, h).expect("frame 1");
        assert!(!d1.duplicate_frame);
        assert!(d1.trigger_card_title_read);
        assert!(d1.trigger_target_prompt_read);

        // 2. Identical duplicate frame skips BOTH reads.
        let d2 = gate.evaluate_frame_bgra(&frame, w, h).expect("frame 2 dup");
        assert!(d2.duplicate_frame);
        assert!(!d2.trigger_card_title_read);
        assert!(!d2.trigger_target_prompt_read);
        assert_eq!(gate.duplicates_skipped(), 1);

        // 3. Paint a bright card hover/selection change strictly inside hand_roi (y in 80..112, x in 32..96).
        for y in 80..112usize {
            for x in 32..96usize {
                let i = (y * (w as usize) + x) * 4;
                frame[i] = 220;
                frame[i + 1] = 220;
                frame[i + 2] = 220;
            }
        }
        let d3 = gate
            .evaluate_frame_bgra(&frame, w, h)
            .expect("frame 3 hand change");
        assert!(!d3.duplicate_frame);
        assert!(d3.trigger_card_title_read);
        assert!(!d3.trigger_target_prompt_read);
        assert!(d3.hand_changed_cells >= 4);

        // 4. Paint a target-selection prompt strictly inside prompt_roi (y in 20..40, x in 36..92).
        for y in 20..40usize {
            for x in 36..92usize {
                let i = (y * (w as usize) + x) * 4;
                frame[i] = 240;
                frame[i + 1] = 240;
                frame[i + 2] = 240;
            }
        }
        let d4 = gate
            .evaluate_frame_bgra(&frame, w, h)
            .expect("frame 4 prompt change");
        assert!(!d4.duplicate_frame);
        assert!(!d4.trigger_card_title_read);
        assert!(d4.trigger_target_prompt_read);
        assert!(d4.prompt_changed_cells >= 4);

        // 5. Simultaneous facts: card selected AND awaiting target prompt while recipient stays unknown.
        gate.apply_full_res_reads(
            None,
            Some("Wild Blade"),
            Some("Choose a friendly target"),
            Some("   "),
        );
        assert_eq!(gate.state().hovered_card_title, None);
        assert_eq!(
            gate.state().selected_card_title.as_deref(),
            Some("Wild Blade")
        );
        assert_eq!(
            gate.state().awaiting_target_prompt.as_deref(),
            Some("Choose a friendly target")
        );
        assert_eq!(gate.state().confirmed_recipient, None);

        // 6. A later read replaces all four facts, so the caller passes what it still sees.
        gate.apply_full_res_reads(None, Some("Wild Blade"), None, Some("Ally Escort"));
        assert_eq!(
            gate.state().selected_card_title.as_deref(),
            Some("Wild Blade")
        );
        assert_eq!(
            gate.state().confirmed_recipient.as_deref(),
            Some("Ally Escort")
        );

        // A fade of 3 luma a frame is under the per-cell threshold of 8 but still adds up.
        let mut fading = frame.clone();
        let mut reads = 0;
        for _ in 0..6 {
            for y in 80..112usize {
                for x in 32..96usize {
                    let i = (y * (w as usize) + x) * 4;
                    for channel in 0..3 {
                        fading[i + channel] -= 3;
                    }
                }
            }
            let d = gate.evaluate_frame_bgra(&fading, w, h).expect("fade");
            assert!(!d.trigger_target_prompt_read);
            reads += u32::from(d.trigger_card_title_read);
        }
        assert_eq!(reads, 2, "18 luma of drift in 3-luma steps");

        // 7. Invalid dimensions / bad ROI config fail closed.
        assert!(gate.evaluate_frame_bgra(&[], 0, 0).is_err());
        let mut bad_cfg = MultiRadixHandGateConfig::default();
        bad_cfg.hand_roi.x0 = 50;
        bad_cfg.hand_roi.x1 = 10;
        assert!(MultiRadixHandTriggerGate::new(bad_cfg).is_err());
    }
}
