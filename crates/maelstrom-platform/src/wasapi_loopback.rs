//! `wasapi_loopback`: Windows 10 20348+ WASAPI per-PID process loopback audio
//! (`VAD\Process_Loopback`, `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`),
//! matching `ProjectMaelstrom.Utilities.ProcessAudioCapture` with zero microphone fallback.

pub const VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK: &str = r"VAD\Process_Loopback";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessLoopbackConfig {
    pub target_pid: u32,
    pub include_process_tree: bool,
}

impl ProcessLoopbackConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.target_pid == 0 {
            return Err("process loopback requires a non-zero target PID (no mic/default fallback)".into());
        }
        Ok(())
    }
}

/// Returns `true` when compiled for Windows with WASAPI per-PID process loopback bindings enabled.
pub fn is_process_loopback_supported() -> bool {
    cfg!(windows)
}

/// Constructs the exact Win32 `AUDIOCLIENT_ACTIVATION_PARAMS` for `ActivateAudioInterfaceAsync`
/// against `VAD\Process_Loopback` (`PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE` or `EXCLUDE`).
#[cfg(windows)]
pub fn build_activation_params(
    cfg: ProcessLoopbackConfig,
) -> Result<windows::Win32::Media::Audio::AUDIOCLIENT_ACTIVATION_PARAMS, String> {
    use windows::Win32::Media::Audio::{
        AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
        AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
        PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    };

    cfg.validate()?;
    let mode = if cfg.include_process_tree {
        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
    } else {
        PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
    };
    Ok(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: cfg.target_pid,
                ProcessLoopbackMode: mode,
            },
        },
    })
}

/// Computes normalized Goertzel spectral energy in `[0.0, 1.0]` at `target_hz` over `samples`.
pub fn goertzel_cue_energy(
    samples: &[f32],
    sample_rate_hz: u32,
    target_hz: f32,
) -> Result<f32, String> {
    if samples.is_empty() || sample_rate_hz == 0 || target_hz <= 0.0 {
        return Err("samples, sample_rate_hz, and target_hz must be positive".into());
    }
    let n = samples.len() as f32;
    let k = (0.5 + (n * target_hz) / (sample_rate_hz as f32)).floor();
    let omega = (2.0 * std::f32::consts::PI * k) / n;
    let coeff = 2.0 * omega.cos();
    let (mut q1, mut q2) = (0.0f32, 0.0f32);
    let mut total_energy = 0.0f32;
    for &x in samples {
        let q0 = coeff * q1 - q2 + x;
        q2 = q1;
        q1 = q0;
        total_energy += x * x;
    }
    if total_energy <= 1e-9 {
        return Ok(0.0);
    }
    let power = (q1 * q1 + q2 * q2 - q1 * q2 * coeff).max(0.0);
    let norm = (power / (n * total_energy * 0.5)).clamp(0.0, 1.0);
    Ok(norm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_loopback_params_reject_zero_pid_and_encode_target_pid() {
        let invalid = ProcessLoopbackConfig {
            target_pid: 0,
            include_process_tree: true,
        };
        assert!(invalid.validate().is_err());

        #[cfg(windows)]
        {
            use windows::Win32::Media::Audio::{
                AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            };
            assert!(is_process_loopback_supported());
            let valid = ProcessLoopbackConfig {
                target_pid: 4242,
                include_process_tree: true,
            };
            let params = build_activation_params(valid).expect("params");
            assert_eq!(
                params.ActivationType,
                AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
            );
            let inner = unsafe { params.Anonymous.ProcessLoopbackParams };
            assert_eq!(inner.TargetProcessId, 4242);
            assert_eq!(
                inner.ProcessLoopbackMode,
                PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
            );
        }
    }

    #[test]
    fn goertzel_cue_energy_detects_target_tone_and_rejects_off_tone() {
        let sr = 16_000u32;
        let samples: Vec<f32> = (0..1024)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * (i as f32) / (sr as f32)).sin())
            .collect();
        let on_tone = goertzel_cue_energy(&samples, sr, 1000.0).expect("on tone");
        let off_tone = goertzel_cue_energy(&samples, sr, 3500.0).expect("off tone");
        assert!(on_tone > 0.7, "expected high on-tone energy, got {on_tone}");
        assert!(off_tone < 0.05, "expected low off-tone energy, got {off_tone}");
    }
}
