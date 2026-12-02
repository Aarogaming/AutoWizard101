//! Zero-dependency deterministic property/fuzz invariant suite for `maelstrom-reflex`
//! (`PROP-INVARIANT-01`, `PROP-TRACK-01`, `PROP-AUDIO-REFLEX-01`).

use maelstrom_reflex::audio_reflex::{
    decode_wav_pcm16_mono, detect_audio_cue_pack, encode_wav_pcm16_mono, AudioCueSpec,
};
use maelstrom_reflex::onnx_detector::UiDetectionBox;
use maelstrom_reflex::target_tracker::{
    ByteTrackAssociator, ByteTrackConfig, DEFAULT_MAX_TRACKS, MAX_LEAD_HORIZON_S,
};

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[test]
fn property_bytetrack_respects_capacity_and_never_emits_nan_under_fuzz_inputs() {
    let mut seed = 0xB77E_1001u64;
    let mut tracker = ByteTrackAssociator::new(ByteTrackConfig::default());

    for tick in 0..300u64 {
        seed = splitmix64(seed);
        let dt_s = match tick % 10 {
            0 => f64::NAN,
            1 => -0.05,
            2 => 0.0,
            _ => 0.016 + ((seed % 20) as f64) * 0.001,
        };

        let mut dets = Vec::new();
        let n = (seed % 12) as usize;
        for j in 0..n {
            seed = splitmix64(seed);
            let x = if tick % 17 == 0 && j == 0 {
                f32::NAN
            } else {
                ((seed % 800) as f32) / 1000.0
            };
            let y = (((seed >> 16) % 800) as f32) / 1000.0;
            let conf = (((seed >> 32) % 100) as f32) / 100.0;
            dets.push(UiDetectionBox {
                cx: x,
                cy: y,
                width: 0.08,
                height: 0.08,
                confidence: conf,
                class_id: j % 3,
            });
        }

        let active = tracker.update(&dets, dt_s);
        assert!(
            active.len() <= DEFAULT_MAX_TRACKS,
            "active track count {} exceeded cap {}",
            active.len(),
            DEFAULT_MAX_TRACKS
        );
        for tr in active {
            assert!(tr.x.is_finite());
            assert!(tr.y.is_finite());
            assert!(tr.vx.is_finite());
            assert!(tr.vy.is_finite());
            let (lx, ly) = tr.lead_position(MAX_LEAD_HORIZON_S * 10.0);
            assert!(lx.is_finite() && ly.is_finite());
        }
    }
}

#[test]
fn property_wav_pcm16_roundtrip_and_cue_pack_never_panic_on_corrupted_bytes() {
    let mut seed = 0xA0D1_0002u64;
    let sr = 16_000u32;

    // 1. Valid synthetic PCM16 roundtrip stays within quantization error (< 1e-3).
    for _ in 0..50 {
        let mut samples = Vec::with_capacity(128);
        for _ in 0..128 {
            seed = splitmix64(seed);
            let v = (((seed % 2000) as f32) / 1000.0) - 1.0;
            samples.push(v);
        }
        let wav = encode_wav_pcm16_mono(sr, &samples);
        let (out_sr, out) = decode_wav_pcm16_mono(&wav).expect("valid wav");
        assert_eq!(out_sr as u32, sr);
        assert_eq!(out.len(), samples.len());
        for (a, b) in samples.iter().zip(out.iter()) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    // 2. Arbitrary truncated/fuzzed byte slices must fail closed without panicking.
    for len in [0usize, 4, 12, 36, 44, 64] {
        let mut junk = vec![0u8; len];
        for b in &mut junk {
            seed = splitmix64(seed);
            *b = seed as u8;
        }
        let _ = decode_wav_pcm16_mono(&junk);
    }

    // 3. Empty cue list or empty sample slice always returns None.
    let cue = AudioCueSpec {
        cue_id: "test".into(),
        target_freq_hz: 1000.0,
        reference_offband_hz: 400.0,
        min_power: 0.1,
        min_snr_ratio: 5.0,
    };
    assert!(detect_audio_cue_pack(&[], 16_000.0, &[cue]).is_none());
    assert!(detect_audio_cue_pack(&[0.5; 64], 16_000.0, &[]).is_none());
}
