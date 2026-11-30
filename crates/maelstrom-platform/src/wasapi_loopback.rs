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
}
