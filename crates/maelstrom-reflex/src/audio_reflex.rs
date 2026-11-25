//! `audio_reflex`: Game-agnostic Goertzel frequency-band energy detector.
//!
//! Enables sub-150ms acoustic reflex triggers (e.g., parry chimes, fishing splashes,
//! rhythm prompts) without game-specific coupling.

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
}
