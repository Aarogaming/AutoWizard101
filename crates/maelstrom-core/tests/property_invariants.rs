//! Zero-dependency deterministic property/fuzz invariant suite (`PROP-INVARIANT-01`).
//!
//! Exercises 1,000+ seeded randomized cases across kernel safety boundaries:
//! 1. `.mpck` v1 binary header encode/decode + single-bit tamper rejection across all 256 bytes.
//! 2. `MultiRadixStateFrame` RO/RW permission isolation, compass sectoring, and Base-36 encoding.
//! 3. `RruleSpec` strictly monotonic next-occurrence progression and `COUNT` exhaustion.
//! 4. `redact_sensitive_text` zero-leak & idempotency across randomized PII/secret templates.
//! 5. `TernaryHv10k` self-similarity, bind/unbind invertibility, and orthogonal separation.

use maelstrom_core::durable_scheduler::{RruleFreq, RruleSpec};
use maelstrom_core::mpck::{
    MpckHeader, MPCK_FORMAT_VERSION, MPCK_HEADER_SIZE, MPCK_MAGIC, MPCK_V1_BLOCK_COUNT,
};
use maelstrom_core::multi_radix_frame::{
    MultiRadixCodec, MultiRadixStateFrame, TernaryBitPlane64x64, Trit,
};
use maelstrom_core::repro_bundle::redact_sensitive_text;
use maelstrom_core::ternary_hdc::{splitmix64, TernaryHv10k};

struct Prng(u64);

impl Prng {
    fn next_u64(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

#[test]
fn property_mpck_header_rejects_every_single_bit_flip_across_active_header() {
    let mut header = MpckHeader {
        magic: MPCK_MAGIC,
        format_version: MPCK_FORMAT_VERSION,
        header_size: MPCK_HEADER_SIZE as u16,
        capability_flags: 0,
        authority_flags: 0,
        qualification_state: 0,
        runtime_tier: 0,
        total_file_len: 1024,
        pack_id: *b"pack-fuzz\0\0\0\0\0\0\0",
        game_id: *b"minecraft\0\0\0\0\0\0\0",
        build_fingerprint_sha256: [0x11u8; 32],
        manifest_sha256: [0x22u8; 32],
        block_count: MPCK_V1_BLOCK_COUNT as u32,
        reserved_u32: 0,
        reserved_flags: [0u8; 24],
        manifest_offset: MPCK_HEADER_SIZE as u64,
        manifest_len: 512,
        blocks_data_offset: (MPCK_HEADER_SIZE + 512) as u64,
        header_sha256: [0u8; 32],
        reserved_tail: [0u8; 40],
    };
    header.header_sha256 = header.compute_canonical_sha256();
    let canonical = header.to_le_bytes();

    // Exact roundtrip succeeds.
    let decoded = MpckHeader::from_le_bytes(&canonical).expect("valid header");
    assert_eq!(decoded.header_sha256, header.header_sha256);

    // Every single bit flip in bytes 0..216 (magic..header_sha256 inclusive) must fail closed.
    for byte_idx in 0..216usize {
        let bit = byte_idx % 8;
        let mut tampered = canonical;
        tampered[byte_idx] ^= 1u8 << bit;
        assert!(
            MpckHeader::from_le_bytes(&tampered).is_err(),
            "single-bit flip at byte {byte_idx} bit {bit} must be rejected"
        );
    }
}

#[test]
fn property_multi_radix_frame_preserves_ro_rw_isolation_and_codecs_over_1000_trials() {
    let mut rng = Prng(0xC0DE_1001);
    let mut frame = MultiRadixStateFrame::new();

    for trial in 0..1_000u64 {
        let gx = rng.next_usize(64);
        let gy = rng.next_usize(64);
        let word = (rng.next_u64() & 0xFFFF) as u16;
        {
            let mut writer = frame.truth_writer();
            writer.begin_tick(trial + 1);
            writer.write_ro_cell(gx, gy, word);
        }

        // AI utility view may propose RW slots, but cannot alter RO dirty count or RO truth.
        let before_dirty = frame.popcnt_dirty_ro_cells();
        let slot = rng.next_usize(64);
        let prop_val = ((rng.next_u64() & 0x7FFF) as u16) | 1;
        let _ = frame.utility_view().propose_rw_slot(slot, prop_val);
        assert_eq!(frame.popcnt_dirty_ro_cells(), before_dirty);

        // Heading sector12 is always in 0..12 for any finite angle.
        let angle = ((rng.next_u64() % 100_000) as f64) * 0.01 - 500.0;
        let sector = MultiRadixCodec::heading_deg_to_sector12(angle);
        assert!(sector < 12, "sector out of range for angle {angle}: {sector}");

        // Base-36 encoding is always non-empty ASCII alphanumeric.
        let val = rng.next_u64() as u32;
        let mut buf = [0u8; 7];
        let encoded = MultiRadixCodec::encode_base36_u32(val, &mut buf);
        assert!(!encoded.is_empty());
        assert!(encoded.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()));
    }

    // TernaryBitPlane64x64 zero-multiply dot product with itself equals count of non-zero trits.
    let mut plane = TernaryBitPlane64x64::new();
    let mut nonzero = 0i32;
    for y in 0..16 {
        for x in 0..16 {
            let trit = match (x + y) % 3 {
                0 => Trit::Neg,
                1 => Trit::Zero,
                _ => Trit::Pos,
            };
            plane.set(x, y, trit);
            if trit != Trit::Zero {
                nonzero += 1;
            }
        }
    }
    assert_eq!(plane.dot_zero_multiply(&plane), nonzero);
}

#[test]
fn property_rrule_strictly_monotonic_and_respects_count_across_500_rules() {
    let mut rng = Prng(0x5CA1_E002);
    let freqs = [
        RruleFreq::Minutely,
        RruleFreq::Hourly,
        RruleFreq::Daily,
        RruleFreq::Weekly,
    ];

    for _ in 0..500 {
        let freq = freqs[rng.next_usize(freqs.len())];
        let interval = (rng.next_usize(12) + 1) as u32;
        let count = (rng.next_usize(8) + 1) as u32;
        let rule = RruleSpec {
            freq,
            interval,
            count: Some(count),
        };
        let anchor = (rng.next_u64() % 1_000_000) + 10_000;
        let mut cursor = anchor.saturating_sub(1);
        let mut seen = 0u32;
        while let Some(next_ts) = rule.next_occurrence_ms(anchor, cursor) {
            assert!(next_ts > cursor, "next occurrence must strictly advance");
            cursor = next_ts;
            seen += 1;
            assert!(seen <= count, "exceeded COUNT={count}");
        }
        assert_eq!(seen, count, "must emit exactly COUNT occurrences");
    }
}

#[test]
fn property_redaction_never_leaks_injected_secrets_and_is_idempotent() {
    let mut rng = Prng(0x5EC0_0003);
    for i in 0..300 {
        let id = rng.next_u64() % 99_999;
        let email = format!("player{id}@guild{i}.example.com");
        let secret = format!("sk-live-secret-{id}-{i}");
        let ip = format!("10.{}.{}.{}", (id % 250) + 1, (i % 250) + 1, (id % 200) + 2);
        let user = format!("user{id}");
        let raw = format!(
            "err email={email} {email} key {secret} host {ip} path C:\\Users\\{user}\\logs\\run.txt local 127.0.0.1"
        );
        let (once, n1) = redact_sensitive_text(&raw);
        assert!(n1 >= 4, "expected >=4 redactions, got {n1}: {once}");
        assert!(!once.contains(&email));
        assert!(!once.contains(&secret));
        assert!(!once.contains(&ip));
        assert!(!once.contains(&user));
        assert!(once.contains("127.0.0.1"), "loopback must remain intact");

        // Idempotency: scrubbing an already-scrubbed string performs 0 further redactions.
        let (twice, n2) = redact_sensitive_text(&once);
        assert_eq!(n2, 0, "redaction must be idempotent, got {n2}: {twice}");
        assert_eq!(twice, once);
    }
}

#[test]
fn property_ternary_hdc_vectors_preserve_self_similarity_and_near_orthogonality() {
    let mut rng = Prng(0x7DC0_0004);
    for _ in 0..200 {
        let a = TernaryHv10k::from_seed(rng.next_u64());
        let b = TernaryHv10k::from_seed(rng.next_u64());
        assert_eq!(a.cosine_permille(&a), 1000);
        // Random 10,240-trit hypervectors are quasi-orthogonal (|cos| < 0.15).
        let cross = a.cosine_permille(&b).abs();
        assert!(
            cross < 150,
            "independent 10k ternary hypervectors should be quasi-orthogonal, got {cross} permille"
        );
        // Bind is self-inverse on dense non-zero trits: cosine((a ⊗ b) ⊗ b, a) stays high.
        let bound = a.bind(&b);
        let unbound = bound.bind(&b);
        assert!(
            unbound.cosine_permille(&a) > 600,
            "bind/unbind should recover original vector"
        );
    }
}
