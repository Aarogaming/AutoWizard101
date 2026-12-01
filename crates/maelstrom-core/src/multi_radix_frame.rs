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
}
