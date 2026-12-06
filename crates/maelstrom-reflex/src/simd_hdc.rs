#![deny(missing_docs)]
//! `simd_hdc`: Explicit `AVX2` SIMD fast path for `10,240`-trit [`TernaryHv10k`] binding and
//! inner-product similarity (`PROP-RUST-ECOSYSTEM-01`, `BLEEDING_EDGE_APPLICABILITY_MATRIX.md` #6).
//!
//! # GlassBox Guarantees
//! - `maelstrom-core::ternary_hdc` remains 100% `#![forbid(unsafe_code)]` as the canonical scalar
//!   reference oracle.
//! - Runtime dispatch uses `std::is_x86_feature_detected!("avx2")` and falls back seamlessly to
//!   the scalar reference on non-AVX2 CPUs.
//! - Differential unit tests assert **bit-exact** equality between `simd_bind_hv10k` /
//!   `simd_dot_hv10k` and scalar `TernaryHv10k::bind` / `TernaryHv10k::dot` across 200 seeded pairs.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.classify.simd-hdc",
        inputs: &["hypervectors"],
        outputs: &["bound-vector", "similarity"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::ternary_hdc::{TernaryHv10k, HV_WORDS};

/// Computes `a ⊗ b` (`TernaryHv10k::bind`) using AVX2 256-bit SIMD when available, with exact
/// scalar fallback.
#[must_use]
pub fn simd_bind_hv10k(a: &TernaryHv10k, b: &TernaryHv10k) -> TernaryHv10k {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: `is_x86_feature_detected!("avx2")` verified AVX2 support on this CPU.
            return unsafe { bind_hv10k_avx2(a, b) };
        }
    }
    a.bind(b)
}

/// Computes the exact integer dot product of two `10,240`-trit [`TernaryHv10k`] vectors using
/// AVX2 256-bit bitwise masks + `POPCNT` when available, with exact scalar fallback.
#[must_use]
pub fn simd_dot_hv10k(a: &TernaryHv10k, b: &TernaryHv10k) -> i32 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: `is_x86_feature_detected!("avx2")` verified AVX2 support on this CPU.
            return unsafe { dot_hv10k_avx2(a, b) };
        }
    }
    a.dot_zero_multiply(b)
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
/// # Safety
/// Caller must verify `is_x86_feature_detected!("avx2")` before invoking.
unsafe fn bind_hv10k_avx2(a: &TernaryHv10k, b: &TernaryHv10k) -> TernaryHv10k {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    let mut pos_words = [0u64; HV_WORDS];
    let mut neg_words = [0u64; HV_WORDS];
    let mut i = 0usize;
    // HV_WORDS = 160 is an exact multiple of 4 (`4 * u64 = 256 bits`).
    while i < HV_WORDS {
        // SAFETY: `i + 4 <= HV_WORDS` (160 % 4 == 0), so all unaligned 256-bit loads/stores
        // stay strictly within the 160-element `[u64; 160]` arrays.
        let ap = _mm256_loadu_si256(a.pos_words.as_ptr().add(i) as *const __m256i);
        let an = _mm256_loadu_si256(a.neg_words.as_ptr().add(i) as *const __m256i);
        let bp = _mm256_loadu_si256(b.pos_words.as_ptr().add(i) as *const __m256i);
        let bn = _mm256_loadu_si256(b.neg_words.as_ptr().add(i) as *const __m256i);

        let same_sign = _mm256_or_si256(_mm256_and_si256(ap, bp), _mm256_and_si256(an, bn));
        let opp_sign = _mm256_or_si256(_mm256_and_si256(ap, bn), _mm256_and_si256(an, bp));

        _mm256_storeu_si256(pos_words.as_mut_ptr().add(i) as *mut __m256i, same_sign);
        _mm256_storeu_si256(neg_words.as_mut_ptr().add(i) as *mut __m256i, opp_sign);
        i += 4;
    }
    TernaryHv10k {
        pos_words,
        neg_words,
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
/// # Safety
/// Caller must verify `is_x86_feature_detected!("avx2")` before invoking.
unsafe fn dot_hv10k_avx2(a: &TernaryHv10k, b: &TernaryHv10k) -> i32 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    let mut pos_acc = 0u32;
    let mut neg_acc = 0u32;
    let mut tmp_pos = [0u64; 4];
    let mut tmp_neg = [0u64; 4];
    let mut i = 0usize;
    while i < HV_WORDS {
        // SAFETY: `i + 4 <= HV_WORDS` (160 % 4 == 0); stack arrays `tmp_pos`/`tmp_neg` are 32 B.
        let ap = _mm256_loadu_si256(a.pos_words.as_ptr().add(i) as *const __m256i);
        let an = _mm256_loadu_si256(a.neg_words.as_ptr().add(i) as *const __m256i);
        let bp = _mm256_loadu_si256(b.pos_words.as_ptr().add(i) as *const __m256i);
        let bn = _mm256_loadu_si256(b.neg_words.as_ptr().add(i) as *const __m256i);

        let agree = _mm256_or_si256(_mm256_and_si256(ap, bp), _mm256_and_si256(an, bn));
        let disagree = _mm256_or_si256(_mm256_and_si256(ap, bn), _mm256_and_si256(an, bp));

        _mm256_storeu_si256(tmp_pos.as_mut_ptr() as *mut __m256i, agree);
        _mm256_storeu_si256(tmp_neg.as_mut_ptr() as *mut __m256i, disagree);
        for k in 0..4 {
            pos_acc = pos_acc.wrapping_add(tmp_pos[k].count_ones());
            neg_acc = neg_acc.wrapping_add(tmp_neg[k].count_ones());
        }
        i += 4;
    }
    (pos_acc as i32) - (neg_acc as i32)
}

use maelstrom_core::data_service::{Capability, CapabilityProvider};

/// Contract of `reflex.classify.simd-hdc`: bind two hypervectors and measure similarity.
pub struct BindAndCompare;

/// The two hypervectors, borrowed.
pub struct HdcPair<'a> {
    /// Left operand.
    pub a: &'a TernaryHv10k,
    /// Right operand.
    pub b: &'a TernaryHv10k,
}

/// Fast-path results beside the scalar oracle's, so a caller can see them agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HdcComparison {
    /// Dot product from [`simd_dot_hv10k`].
    pub dot: i32,
    /// Dot product from the scalar reference.
    pub scalar_dot: i32,
    /// Whether [`simd_bind_hv10k`] equals the scalar bind bit for bit.
    pub bind_matches_scalar: bool,
}

impl Capability for BindAndCompare {
    const ID: &'static str = "reflex.classify.simd-hdc";
    type Request<'a> = HdcPair<'a>;
    type Response = HdcComparison;
}

/// Answers [`BindAndCompare`] with the AVX2 path (scalar fallback) and the scalar oracle.
pub struct HdcComparer;

impl CapabilityProvider<BindAndCompare> for HdcComparer {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, r: HdcPair<'_>) -> HdcComparison {
        HdcComparison {
            dot: simd_dot_hv10k(r.a, r.b),
            scalar_dot: r.a.dot_zero_multiply(r.b),
            bind_matches_scalar: simd_bind_hv10k(r.a, r.b) == r.a.bind(r.b),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::ternary_hdc::splitmix64;

    #[test]
    fn simd_hdc_matches_scalar_reference_bit_for_bit_across_200_seeded_pairs() {
        let mut seed = 0xA7C2_1001u64;
        for _ in 0..200 {
            seed = splitmix64(seed);
            let a = TernaryHv10k::from_seed(seed);
            seed = splitmix64(seed);
            let b = TernaryHv10k::from_seed(seed);

            assert_eq!(simd_bind_hv10k(&a, &b), a.bind(&b));
            assert_eq!(simd_dot_hv10k(&a, &b), a.dot_zero_multiply(&b));
        }
    }
}
