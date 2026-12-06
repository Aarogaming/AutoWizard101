//! `audio_reflex`: Game-agnostic Goertzel frequency-band energy detector.
//!
//! Enables sub-150ms acoustic reflex triggers (e.g., parry chimes, fishing splashes,
//! rhythm prompts) without game-specific coupling.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.audio.goertzel-cues",
        inputs: &["pcm-audio", "cue-specs"],
        outputs: &["cue-matches"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use core::f32::consts::PI;

/// Computes normalized Goertzel magnitude squared for `target_freq_hz` over `samples`.
pub fn goertzel_power(samples: &[f32], sample_rate_hz: f32, target_freq_hz: f32) -> f32 {
    if samples.is_empty() || sample_rate_hz <= 0.0 {
        return 0.0;
    }
    let k = (0.5 + (samples.len() as f32 * target_freq_hz) / sample_rate_hz).floor();
    let omega = (2.0 * PI * k) / samples.len() as f32;
    let coeff = 2.0 * omega.cos();
    let mut q1 = 0.0_f32;
    let mut q2 = 0.0_f32;

    for &s in samples {
        let q0 = coeff * q1 - q2 + s;
        q2 = q1;
        q1 = q0;
    }

    (q1 * q1 + q2 * q2 - q1 * q2 * coeff).max(0.0) / (samples.len() as f32 * samples.len() as f32)
}

/// Declarative frequency-band cue descriptor for game-agnostic acoustic triggers (`PROP-AUDIO-REFLEX-01`).
#[derive(Debug, Clone, PartialEq)]
pub struct AudioCueSpec {
    pub cue_id: String,
    pub target_freq_hz: f32,
    pub reference_offband_hz: f32,
    pub min_power: f32,
    pub min_snr_ratio: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioCueMatch {
    pub cue_id: String,
    pub target_power: f32,
    pub snr_ratio: f32,
}

/// Evaluates a multi-game cue pack against a mono PCM slice and returns the highest-SNR matching cue.
pub fn detect_audio_cue_pack(
    samples: &[f32],
    sample_rate_hz: f32,
    cues: &[AudioCueSpec],
) -> Option<AudioCueMatch> {
    let mut best: Option<AudioCueMatch> = None;
    for cue in cues {
        let p_target = goertzel_power(samples, sample_rate_hz, cue.target_freq_hz);
        if p_target < cue.min_power {
            continue;
        }
        let p_off = goertzel_power(samples, sample_rate_hz, cue.reference_offband_hz).max(1e-7);
        let snr = p_target / p_off;
        if snr >= cue.min_snr_ratio {
            let replace = match &best {
                None => true,
                Some(prev) => snr > prev.snr_ratio,
            };
            if replace {
                best = Some(AudioCueMatch {
                    cue_id: cue.cue_id.clone(),
                    target_power: p_target,
                    snr_ratio: snr,
                });
            }
        }
    }
    best
}

/// Minimal zero-dependency 16-bit PCM mono RIFF/WAVE decoder for offline cue-pack fixtures.
pub fn decode_wav_pcm16_mono(bytes: &[u8]) -> Result<(f32, Vec<f32>), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid RIFF/WAVE header".to_string());
    }
    let audio_fmt = u16::from_le_bytes([bytes[20], bytes[21]]);
    let channels = u16::from_le_bytes([bytes[22], bytes[23]]);
    let sample_rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let bits_per_sample = u16::from_le_bytes([bytes[34], bytes[35]]);
    if audio_fmt != 1 || channels != 1 || bits_per_sample != 16 || sample_rate == 0 {
        return Err("only 16-bit PCM mono WAV is supported".to_string());
    }
    if &bytes[36..40] != b"data" {
        return Err("expected canonical data chunk at offset 36".to_string());
    }
    let data_len = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as usize;
    let payload = bytes
        .get(44..44 + data_len)
        .ok_or_else(|| "truncated WAV data chunk".to_string())?;
    let mut out = Vec::with_capacity(payload.len() / 2);
    for pair in payload.chunks_exact(2) {
        let s = i16::from_le_bytes([pair[0], pair[1]]);
        out.push(s as f32 / 32768.0);
    }
    Ok((sample_rate as f32, out))
}

/// Encodes mono normalized `[-1.0, 1.0]` samples as a canonical 44-byte-header PCM16 WAV.
pub fn encode_wav_pcm16_mono(sample_rate_hz: u32, samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sample_rate_hz.saturating_mul(2);
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&sample_rate_hz.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let q = (clamped * 32767.0).round() as i16;
        buf.extend_from_slice(&q.to_le_bytes());
    }
    buf
}

use maelstrom_core::data_service::{Capability, CapabilityProvider};

/// Contract of `reflex.audio.goertzel-cues`: the best-SNR cue of a pack found in PCM.
pub struct MatchAudioCues;

/// Mono PCM and the cue pack to test it against; saved or synthetic samples only.
pub struct CueMatchRequest<'a> {
    /// Mono samples in `[-1.0, 1.0]`.
    pub samples: &'a [f32],
    /// Sampling rate of `samples` in hertz.
    pub sample_rate_hz: f32,
    /// Candidate cues; the highest-SNR passing one wins.
    pub cues: &'a [AudioCueSpec],
}

impl Capability for MatchAudioCues {
    const ID: &'static str = "reflex.audio.goertzel-cues";
    type Request<'a> = CueMatchRequest<'a>;
    type Response = Option<AudioCueMatch>;
}

/// Answers [`MatchAudioCues`] with [`detect_audio_cue_pack`]; reads no device.
pub struct CuePackMatcher;

impl CapabilityProvider<MatchAudioCues> for CuePackMatcher {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, r: CueMatchRequest<'_>) -> Option<AudioCueMatch> {
        detect_audio_cue_pack(r.samples, r.sample_rate_hz, r.cues)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_goertzel_detects_target_tone() {
        let sr = 8000.0;
        let freq = 1000.0;
        let samples: Vec<f32> = (0..256)
            .map(|i| (2.0 * PI * freq * (i as f32) / sr).sin())
            .collect();
        let p_target = goertzel_power(&samples, sr, 1000.0);
        let p_off = goertzel_power(&samples, sr, 400.0);
        assert!(p_target > 0.1);
        assert!(p_target > p_off * 10.0);
    }

    #[test]
    fn multi_game_synthetic_wav_cue_pack_distinguishes_cues_and_rejects_silence() {
        let sr = 16_000u32;
        let cues = vec![
            AudioCueSpec {
                cue_id: "w101.fishing_splash".into(),
                target_freq_hz: 1250.0,
                reference_offband_hz: 500.0,
                min_power: 0.08,
                min_snr_ratio: 10.0,
            },
            AudioCueSpec {
                cue_id: "minecraft.bobber_splash".into(),
                target_freq_hz: 1875.0,
                reference_offband_hz: 500.0,
                min_power: 0.08,
                min_snr_ratio: 10.0,
            },
            AudioCueSpec {
                cue_id: "arpg.parry_chime".into(),
                target_freq_hz: 2625.0,
                reference_offband_hz: 500.0,
                min_power: 0.08,
                min_snr_ratio: 10.0,
            },
        ];

        for (expected_id, freq) in [
            ("w101.fishing_splash", 1250.0f32),
            ("minecraft.bobber_splash", 1875.0f32),
            ("arpg.parry_chime", 2625.0f32),
        ] {
            let pcm: Vec<f32> = (0..512)
                .map(|i| 0.8 * (2.0 * PI * freq * (i as f32) / (sr as f32)).sin())
                .collect();
            let wav = encode_wav_pcm16_mono(sr, &pcm);
            let (decoded_sr, decoded) = decode_wav_pcm16_mono(&wav).expect("decode wav");
            let hit =
                detect_audio_cue_pack(&decoded, decoded_sr, &cues).expect("expected cue match");
            assert_eq!(hit.cue_id, expected_id);
        }

        // Silence fixture must never false-trigger.
        let silent_wav = encode_wav_pcm16_mono(sr, &vec![0.0f32; 512]);
        let (decoded_sr, silent) = decode_wav_pcm16_mono(&silent_wav).expect("decode silent");
        assert!(detect_audio_cue_pack(&silent, decoded_sr, &cues).is_none());
    }
}
