//! `wasapi_loopback`: Windows 10 20348+ WASAPI per-PID process loopback audio
//! (`VAD\Process_Loopback`, `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`),
//! matching `ProjectMaelstrom.Utilities.ProcessAudioCapture` with zero microphone fallback.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.audio.process-loopback",
        inputs: &["pid"],
        outputs: &["pcm-samples", "cue-energy"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

pub const VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK: &str = r"VAD\Process_Loopback";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessLoopbackConfig {
    pub target_pid: u32,
    pub include_process_tree: bool,
}

impl ProcessLoopbackConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.target_pid == 0 {
            return Err(
                "process loopback requires a non-zero target PID (no mic/default fallback)".into(),
            );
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

/// Bounded ring buffer of recent mono `f32` PCM samples from a per-PID WASAPI loopback stream.
#[derive(Debug, Clone)]
pub struct ProcessAudioRing {
    sample_rate_hz: u32,
    capacity: usize,
    samples: std::collections::VecDeque<f32>,
}

impl ProcessAudioRing {
    pub fn new(sample_rate_hz: u32, capacity: usize) -> Self {
        Self {
            sample_rate_hz: sample_rate_hz.max(1),
            capacity: capacity.max(64),
            samples: std::collections::VecDeque::with_capacity(capacity.max(64)),
        }
    }

    pub fn push_samples(&mut self, incoming: &[f32]) {
        for &s in incoming {
            if self.samples.len() >= self.capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(s);
        }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn evaluate_cue_hz(&self, target_hz: f32) -> Result<f32, String> {
        let slice: Vec<f32> = self.samples.iter().copied().collect();
        goertzel_cue_energy(&slice, self.sample_rate_hz, target_hz)
    }
}

/// Live Windows COM MTA `VAD\Process_Loopback` capture pump (`PROP-AUDIO-REFLEX-01`),
/// writing downmixed mono `f32` PCM samples into `ProcessAudioRing` with zero mic fallback.
#[cfg(windows)]
pub struct WasapiLoopbackPump {
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

// SAFETY: Exact `#[repr(C)]` COM vtable layout for `IActivateAudioInterfaceCompletionHandler` (`IUnknown` + `ActivateCompleted`).
#[cfg(windows)]
#[repr(C)]
struct LoopbackHandlerVtbl {
    query_interface: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *const windows::core::GUID,
        *mut *mut std::ffi::c_void,
    ) -> windows::core::HRESULT,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    // SAFETY: COM `IActivateAudioInterfaceCompletionHandler::ActivateCompleted` vtable slot.
    activate_completed: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
    ) -> windows::core::HRESULT,
}

#[cfg(windows)]
#[repr(C)]
struct LoopbackCompletionHandler {
    vtbl: *const LoopbackHandlerVtbl,
    ref_count: std::sync::atomic::AtomicU32,
    tx: std::sync::Mutex<
        Option<std::sync::mpsc::Sender<Result<windows::Win32::Media::Audio::IAudioClient, String>>>,
    >,
}

#[cfg(windows)]
impl LoopbackCompletionHandler {
    const VTBL: LoopbackHandlerVtbl = LoopbackHandlerVtbl {
        query_interface: Self::qi,
        add_ref: Self::add_ref,
        release: Self::release,
        activate_completed: Self::activate_completed,
    };

    fn into_interface(
        tx: std::sync::mpsc::Sender<Result<windows::Win32::Media::Audio::IAudioClient, String>>,
    ) -> windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler {
        use windows::core::Interface;
        let boxed = Box::new(Self {
            vtbl: &Self::VTBL,
            ref_count: std::sync::atomic::AtomicU32::new(1),
            tx: std::sync::Mutex::new(Some(tx)),
        });
        let raw = Box::into_raw(boxed) as *mut std::ffi::c_void;
        // SAFETY: `LoopbackCompletionHandler` begins with `&Self::VTBL` matching `IActivateAudioInterfaceCompletionHandler`
        // ABI and starts at `ref_count = 1`, transferring ownership to COM `Release`.
        unsafe {
            windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler::from_raw(raw)
        }
    }

    // SAFETY: COM `IUnknown::QueryInterface` implementation checking null pointers before reading `iid` or writing `out`.
    unsafe extern "system" fn qi(
        this: *mut std::ffi::c_void,
        iid: *const windows::core::GUID,
        out: *mut *mut std::ffi::c_void,
    ) -> windows::core::HRESULT {
        use windows::core::Interface;
        if out.is_null() || iid.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        let g = *iid;
        if g == windows::core::IUnknown::IID
            || g == windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler::IID
            || g == windows::Win32::System::Com::IAgileObject::IID
        {
            *out = this;
            Self::add_ref(this);
            windows::Win32::Foundation::S_OK
        } else {
            *out = std::ptr::null_mut();
            windows::Win32::Foundation::E_NOINTERFACE
        }
    }

    // SAFETY: `this` points to a heap-allocated `LoopbackCompletionHandler` with atomic `ref_count >= 1`.
    unsafe extern "system" fn add_ref(this: *mut std::ffi::c_void) -> u32 {
        let me = &*(this as *const Self);
        me.ref_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }

    // SAFETY: Atomic Release/Acquire refcount decrement reclaiming `Box::from_raw` iff `prev == 1`.
    unsafe extern "system" fn release(this: *mut std::ffi::c_void) -> u32 {
        let me = &*(this as *const Self);
        let prev = me
            .ref_count
            .fetch_sub(1, std::sync::atomic::Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
            drop(Box::from_raw(this as *mut Self));
        }
        prev - 1
    }

    // SAFETY: Invoked by WASAPI MTA completion thread while `this` holds an active COM reference; `op_raw` is null-checked.
    unsafe extern "system" fn activate_completed(
        this: *mut std::ffi::c_void,
        op_raw: *mut std::ffi::c_void,
    ) -> windows::core::HRESULT {
        use windows::core::Interface;
        use windows::Win32::Media::Audio::{IActivateAudioInterfaceAsyncOperation, IAudioClient};
        let me = &*(this as *const Self);
        let res = (|| -> Result<IAudioClient, String> {
            if op_raw.is_null() {
                return Err("null activation operation".into());
            }
            let op = IActivateAudioInterfaceAsyncOperation::from_raw_borrowed(&op_raw)
                .ok_or_else(|| "invalid activation operation".to_string())?;
            let mut hr = windows::core::HRESULT(0);
            let mut unk: Option<windows::core::IUnknown> = None;
            op.GetActivateResult(&mut hr, &mut unk)
                .map_err(|e| format!("GetActivateResult: {e}"))?;
            hr.ok().map_err(|e| format!("WASAPI activate hr: {e}"))?;
            let unk = unk.ok_or_else(|| "null activated IUnknown".to_string())?;
            unk.cast::<IAudioClient>()
                .map_err(|e| format!("cast IAudioClient: {e}"))
        })();
        if let Ok(mut slot) = me.tx.lock() {
            if let Some(tx) = slot.take() {
                let _ = tx.send(res);
            }
        }
        windows::Win32::Foundation::S_OK
    }
}

#[cfg(windows)]
impl WasapiLoopbackPump {
    pub fn start(
        cfg: ProcessLoopbackConfig,
        ring: std::sync::Arc<std::sync::Mutex<ProcessAudioRing>>,
    ) -> Result<Self, String> {
        cfg.validate()?;
        let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = std::sync::Arc::clone(&stop_flag);
        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let join = std::thread::Builder::new()
            .name("maelstrom-wasapi-loopback".into())
            .spawn(move || {
                use std::sync::atomic::Ordering;
                use windows::core::w;
                use windows::Win32::Media::Audio::{
                    ActivateAudioInterfaceAsync, IActivateAudioInterfaceCompletionHandler,
                    IAudioCaptureClient, IAudioClient, AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
                };
                use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
                use windows::Win32::System::Com::{
                    CoInitializeEx, CoUninitialize, BLOB, COINIT_MULTITHREADED,
                };

                // SAFETY: Dedicated worker thread enters COM MTA once and balances with CoUninitialize on exit.
                let co_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let co_init_ok = co_hr.is_ok();

                let setup =
                    (|| -> Result<(IAudioClient, IAudioCaptureClient, u16, u16), String> {
                        let mut params = build_activation_params(cfg)?;
                        let mut pv = PROPVARIANT::default();
                        // SAFETY: `params` outlives `ActivateAudioInterfaceAsync` (blocks until `act_rx` resolves).
                        unsafe {
                            // VT_BLOB = 65
                            (*pv.Anonymous.Anonymous).vt = windows::Win32::System::Variant::VT_BLOB;
                            (*pv.Anonymous.Anonymous).Anonymous.blob = BLOB {
                                cbSize: std::mem::size_of_val(&params) as u32,
                                pBlobData: (&mut params as *mut _) as *mut u8,
                            };
                        }
                        let (act_tx, act_rx) = std::sync::mpsc::channel();
                        let handler: IActivateAudioInterfaceCompletionHandler =
                            LoopbackCompletionHandler::into_interface(act_tx);
                        // SAFETY: `pv` and `handler` are valid COM/PROPVARIANT inputs for `VAD\Process_Loopback`.
                        let _op = unsafe {
                            ActivateAudioInterfaceAsync(
                                w!("VAD\\Process_Loopback"),
                                &<IAudioClient as windows::core::Interface>::IID,
                                Some(&pv),
                                &handler,
                            )
                        }
                        .map_err(|e| format!("ActivateAudioInterfaceAsync: {e}"))?;

                        let client = act_rx
                            .recv_timeout(std::time::Duration::from_secs(3))
                            .map_err(|e| format!("WASAPI activation timeout: {e}"))??;

                        // Request device mix format and free the COM-allocated WAVEFORMATEX via CoTaskMemFree.
                        // SAFETY: `fmt_ptr` is non-null on `Ok` and freed once after `Initialize`.
                        let fmt_ptr = unsafe { client.GetMixFormat() }
                            .map_err(|e| format!("GetMixFormat: {e}"))?;
                        let fmt: WAVEFORMATEX = unsafe { *fmt_ptr };
                        let channels = fmt.nChannels.max(1);
                        let bits = fmt.wBitsPerSample;

                        // SAFETY: `fmt_ptr` is valid; 10_000_000 = 1s ring in 100ns Win32 REFERENCE_TIME units.
                        unsafe {
                            client.Initialize(
                                AUDCLNT_SHAREMODE_SHARED,
                                AUDCLNT_STREAMFLAGS_LOOPBACK,
                                10_000_000,
                                0,
                                fmt_ptr,
                                None,
                            )
                        }
                        .map_err(|e| format!("IAudioClient::Initialize: {e}"))?;
                        // SAFETY: `fmt_ptr` was allocated by `GetMixFormat` and is no longer dereferenced.
                        unsafe {
                            windows::Win32::System::Com::CoTaskMemFree(Some(fmt_ptr as *const _));
                        }

                        let capture: IAudioCaptureClient = unsafe { client.GetService() }
                            .map_err(|e| format!("GetService(IAudioCaptureClient): {e}"))?;
                        unsafe { client.Start() }
                            .map_err(|e| format!("IAudioClient::Start: {e}"))?;
                        Ok((client, capture, channels, bits))
                    })();

                match setup {
                    Ok((client, capture, channels, bits)) => {
                        let _ = init_tx.send(Ok(()));
                        while !stop_bg.load(Ordering::Acquire) {
                            // SAFETY: `capture` is an active `IAudioCaptureClient` on this COM MTA worker thread;
                            // `GetBuffer` slice is read only when `bits == 32 && !data_ptr.is_null()` before `ReleaseBuffer`.
                            let mut packet_len =
                                unsafe { capture.GetNextPacketSize() }.unwrap_or(0);
                            while packet_len > 0 {
                                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                                let mut num_frames: u32 = 0;
                                let mut flags: u32 = 0;
                                if unsafe {
                                    capture.GetBuffer(
                                        &mut data_ptr,
                                        &mut num_frames,
                                        &mut flags,
                                        None,
                                        None,
                                    )
                                }
                                .is_ok()
                                {
                                    if !data_ptr.is_null() && num_frames > 0 && bits == 32 {
                                        let ch = channels as usize;
                                        // SAFETY: `data_ptr` holds `num_frames * channels` 32-bit float PCM samples until `ReleaseBuffer`.
                                        let floats = unsafe {
                                            std::slice::from_raw_parts(
                                                data_ptr as *const f32,
                                                (num_frames as usize) * ch,
                                            )
                                        };
                                        let mono: Vec<f32> = floats
                                            .chunks_exact(ch)
                                            .map(|frame| frame.iter().sum::<f32>() / (ch as f32))
                                            .collect();
                                        if let Ok(mut guard) = ring.lock() {
                                            guard.push_samples(&mono);
                                        }
                                    }
                                    // SAFETY: Releases the active WASAPI packet acquired by `GetBuffer` above, then queries next size.
                                    let _ = unsafe { capture.ReleaseBuffer(num_frames) };
                                }
                                packet_len = unsafe { capture.GetNextPacketSize() }.unwrap_or(0);
                            }
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        // SAFETY: Stops the owned `IAudioClient` stream before COM teardown.
                        let _ = unsafe { client.Stop() };
                    }
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                    }
                }

                if co_init_ok {
                    // SAFETY: Balances the successful `CoInitializeEx(COINIT_MULTITHREADED)` on this worker thread.
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|e| format!("spawn wasapi loopback thread: {e}"))?;

        init_rx
            .recv()
            .map_err(|e| format!("wasapi loopback init channel: {e}"))??;
        Ok(Self {
            stop_flag,
            join: Some(join),
        })
    }
}

#[cfg(windows)]
impl Drop for WasapiLoopbackPump {
    fn drop(&mut self) {
        self.stop_flag
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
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
        assert!(
            off_tone < 0.05,
            "expected low off-tone energy, got {off_tone}"
        );

        let mut ring = ProcessAudioRing::new(sr, 1024);
        ring.push_samples(&samples);
        assert_eq!(ring.len(), 1024);
        assert!(ring.evaluate_cue_hz(1000.0).unwrap() > 0.7);
    }
}
