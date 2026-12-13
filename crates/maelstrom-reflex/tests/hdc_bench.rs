//! Timing comparison of the AVX2 hypervector bind/dot against the scalar reference.
//!
//! Ignored by default: timing is only meaningful in release builds and is an ambient-clock
//! measurement, so it belongs in a bench-style test, never in library code. Run with
//! `cargo test -p maelstrom-reflex --release --test hdc_bench -- --ignored --nocapture`.
//! It first asserts both paths agree, then prints nanoseconds per call; it asserts nothing about
//! speed because the result depends on the machine.

use maelstrom_core::ternary_hdc::TernaryHv10k;
use maelstrom_reflex::simd_hdc::{simd_bind_hv10k, simd_dot_hv10k};
use std::hint::black_box;
use std::time::Instant;

/// Calls per measurement; large enough that clock granularity is negligible.
const ITERATIONS: u32 = 200_000;

#[test]
#[ignore = "timing measurement; run explicitly in release"]
fn simd_and_scalar_agree_and_are_timed() {
    let a = TernaryHv10k::from_seed(1);
    let b = TernaryHv10k::from_seed(2);
    assert_eq!(simd_bind_hv10k(&a, &b), a.bind(&b), "bind must match the scalar reference");
    assert_eq!(simd_dot_hv10k(&a, &b), a.dot_zero_multiply(&b), "dot must match the scalar reference");

    let time = |label: &str, f: &dyn Fn() -> i64| {
        let start = Instant::now();
        let mut acc = 0i64;
        for _ in 0..ITERATIONS {
            acc = acc.wrapping_add(black_box(f()));
        }
        let ns = start.elapsed().as_nanos() as f64 / f64::from(ITERATIONS);
        println!("{label}: {ns:.1} ns/call (checksum {acc})");
    };
    time("simd dot   ", &|| i64::from(simd_dot_hv10k(black_box(&a), black_box(&b))));
    time("scalar dot ", &|| i64::from(black_box(&a).dot_zero_multiply(black_box(&b))));
    time("simd bind  ", &|| simd_bind_hv10k(black_box(&a), black_box(&b)).pos_words[0] as i64);
    time("scalar bind", &|| black_box(&a).bind(black_box(&b)).pos_words[0] as i64);
}
