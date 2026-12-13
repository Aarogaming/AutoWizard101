//! `audio_capture`: pure PCM-to-Goertzel cue helper plus a diagnostic default-input probe.
//! The probe is not a capture owner and is not invoked by tests or production; live audio
//! capture remains with the existing single-owner desktop bridge.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.audio.cue-energy",
        inputs: &["pcm-audio"],
        outputs: &["cue-energy", "device-info"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use cpal::traits::{DeviceTrait, HostTrait};

/// Describes an available OS audio input device for tone/chime monitoring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioInputInfo {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Diagnostic-only default-input configuration lookup. This does not open, hold or read a device
/// and is not used by production capture; the desktop bridge remains the single audio owner.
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

use maelstrom_core::data_service::{Capability, CapabilityProvider};

/// Contract of `reflex.audio.cue-energy`: Goertzel energy of one frequency in a PCM slice.
pub struct MeasureCueEnergy;

/// Mono PCM and the frequency to measure; saved or synthetic samples only, never a device.
pub struct CueEnergyRequest<'a> {
    /// Mono-mixed samples in `[-1.0, 1.0]`.
    pub samples: &'a [f32],
    /// Sampling rate of `samples` in hertz.
    pub sample_rate: f32,
    /// Cue frequency to measure in hertz.
    pub target_hz: f32,
}

impl Capability for MeasureCueEnergy {
    const ID: &'static str = "reflex.audio.cue-energy";
    type Request<'a> = CueEnergyRequest<'a>;
    type Response = f32;
}

/// Answers [`MeasureCueEnergy`] with [`detect_pcm_cue_energy`]; opens no audio device.
pub struct CueEnergyMeter;

impl CapabilityProvider<MeasureCueEnergy> for CueEnergyMeter {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, r: CueEnergyRequest<'_>) -> f32 {
        detect_pcm_cue_energy(r.samples, r.sample_rate, r.target_hz)
    }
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
    }

    #[test]
    fn rejects_empty_or_invalid_pcm_inputs_without_touching_devices() {
        assert_eq!(0.0, detect_pcm_cue_energy(&[], 16_000.0, 880.0));
        assert_eq!(0.0, detect_pcm_cue_energy(&[0.0; 32], 0.0, 880.0));
        assert_eq!(0.0, detect_pcm_cue_energy(&[0.0; 32], 16_000.0, 0.0));
        assert_eq!(0.0, detect_pcm_cue_energy(&[0.0; 32], -16_000.0, 880.0));
    }

    #[test]
    fn reports_zero_energy_for_silence() {
        assert_eq!(0.0, detect_pcm_cue_energy(&[0.0; 512], 16_000.0, 880.0));
    }
}
