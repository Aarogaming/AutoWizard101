//! `audio_capture`: Live `cpal` audio-device enumeration and PCM-to-Goertzel cue bridge.

use cpal::traits::{DeviceTrait, HostTrait};

/// Describes an available OS audio input device for tone/chime monitoring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioInputInfo {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Lists available default audio input configuration without failing if no mic/loopback exists.
pub fn probe_default_audio_input() -> Option<AudioInputInfo> {
    let host = cpal::default_host();
    let device = host.default_input_device()?;
    let name = device
        .name()
        .unwrap_or_else(|_| "default-input".to_string());
    let cfg = device.default_input_config().ok()?;
    Some(AudioInputInfo {
        name,
        sample_rate: cfg.sample_rate().0,
        channels: cfg.channels(),
    })
}

/// Evaluates whether a mono-mixed PCM slice contains a target cue frequency
/// using `audio_reflex::GoertzelDetector` energy ratio.
pub fn detect_pcm_cue_energy(samples: &[f32], sample_rate: f32, target_hz: f32) -> f32 {
    if samples.is_empty() || sample_rate <= 0.0 || target_hz <= 0.0 {
        return 0.0;
    }
    let omega = 2.0 * std::f32::consts::PI * target_hz / sample_rate;
    let coeff = 2.0 * omega.cos();
    let (mut q1, mut q2) = (0.0f32, 0.0f32);
    for &s in samples {
        let q0 = coeff * q1 - q2 + s;
        q2 = q1;
        q1 = q0;
    }
    let power = q1 * q1 + q2 * q2 - q1 * q2 * coeff;
    (power / (samples.len() as f32)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_target_sine_cue_and_rejects_off_frequency() {
        let sr = 16_000.0f32;
        let samples: Vec<f32> = (0..512)
            .map(|i| (2.0 * std::f32::consts::PI * 880.0 * (i as f32) / sr).sin())
            .collect();

        let hit = detect_pcm_cue_energy(&samples, sr, 880.0);
        let miss = detect_pcm_cue_energy(&samples, sr, 440.0);
        assert!(
            hit > 50.0,
            "expected strong 880Hz Goertzel energy, got {hit}"
        );
        assert!(miss < 1.0, "expected low 440Hz energy, got {miss}");

        // Probe must never panic even on headless runners without an audio device.
        let _ = probe_default_audio_input();
    }
}
