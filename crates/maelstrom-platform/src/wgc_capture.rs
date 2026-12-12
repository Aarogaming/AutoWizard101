//! `wgc_capture`: Native Windows.Graphics.Capture (WGC) + D3D11 staging readback
//! (`PROP-CAPTURE-01`), replacing C#'s `WindowObserver.cs` / `WorkspaceCapture.cs`.
//!
//! # Invariants & Fail-Closed Guarantees
//! - Double-buffered free-threaded frame pool (`WGC_FRAME_POOL_BUFFERS = 2`) per Microsoft WGC
//!   guidance so DWM can write the next frame while the consumer reads back the current one.
//! - Rejects `HWND == 0`, minimized (`IsIconic`) windows, and zero-area capture items on open.
//! - Non-zero COM `HRESULT` failures from `TryGetNextFrame` propagate as `Err(...)` instead of
//!   being silently masked as `Ok(None)`.
//! - Every usable frame records its DWM `SystemRelativeTime` (`frame_timestamp_ms`) and monotonic
//!   `frame_seq`, and is cached in `last_frame` so sequential `capture-frame-meta` and
//!   `evaluate-sensors` calls can inspect and measure the exact same frame.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.capture.wgc",
        inputs: &["window-handle"],
        outputs: &["bgra-frames"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Double-buffered WGC frame pool size recommended so DWM presentation does not stall on readback.
pub const WGC_FRAME_POOL_BUFFERS: i32 = 2;

/// Default bounded wait window (ms) for the first usable DWM frame after `StartCapture()`.
/// No measurement of first-frame latency exists yet (Codex's P-1 run only showed it is not
/// immediate after `StartCapture()`); 1500 ms is a policy bound, generous for a 60 Hz compositor
/// and still short enough to keep the pipe responsive. Record `waited_ms` from live receipts
/// before tightening it.
pub const DEFAULT_WGC_FIRST_FRAME_WAIT_MS: u64 = 1_500;

/// Maximum caller-requested WGC wait window (ms) accepted over the local pipe.
pub const MAX_WGC_WAIT_MS: u64 = 5_000;

/// Poll interval (ms) used inside [`WgcWindowCapturer::grab_frame_with_timeout`] (approx. 1 frame
/// at 60 Hz) so first-frame readiness returns promptly without busy-spinning.
pub const WGC_FRAME_POLL_INTERVAL_MS: u64 = 15;

/// Single CPU-staged BGRA8 frame captured from Windows.Graphics.Capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgcFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Monotonic per-capturer frame sequence number (`1, 2, ...`).
    pub frame_seq: u64,
    /// DWM `SystemRelativeTime` converted from 100-nanosecond ticks to milliseconds.
    pub frame_timestamp_ms: u64,
}

impl WgcFrame {
    /// Returns `true` iff dimensions are positive and `bgra` holds exactly `width * height * 4` bytes.
    pub fn is_usable(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|px| px.checked_mul(4))
            .is_some_and(|expected| self.bgra.len() == expected)
    }

    /// This frame's capture time on the host clock. `frame_timestamp_ms` is DWM
    /// `SystemRelativeTime` (time since boot), a different clock from the host's monotonic
    /// one, so it must not be published as `captured_ms` directly; `clock` (one per capturer)
    /// maps it from `received_host_ms`, the host time the frame was taken from the pool.
    /// `None` when DWM gave no timestamp.
    pub fn host_capture(
        &self,
        clock: &mut maelstrom_core::capture_clock::CaptureClock,
        received_host_ms: u64,
    ) -> Option<maelstrom_core::capture_clock::HostCapture> {
        clock.observe(self.frame_timestamp_ms, received_host_ms)
    }
}

/// Computes the bounded number of poll sleeps (`WGC_FRAME_POLL_INTERVAL_MS` each) for `timeout_ms`.
pub fn bounded_wgc_poll_attempts(timeout_ms: u64) -> u64 {
    let clamped = timeout_ms.min(MAX_WGC_WAIT_MS);
    if clamped == 0 {
        0
    } else {
        clamped.div_ceil(WGC_FRAME_POLL_INTERVAL_MS)
    }
}

/// Returns `true` if Windows.Graphics.Capture (`GraphicsCaptureSession::IsSupported`) is available.
#[cfg(windows)]
pub fn is_wgc_supported() -> bool {
    windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

#[cfg(not(windows))]
pub fn is_wgc_supported() -> bool {
    false
}

/// Bounded Windows.Graphics.Capture session for a single `HWND`, with D3D11 CPU staging readback
/// and latest-frame caching for same-frame metadata + sensor evaluation.
#[cfg(windows)]
pub struct WgcWindowCapturer {
    d3d_device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    d3d_context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    frame_pool: windows::Graphics::Capture::Direct3D11CaptureFramePool,
    session: windows::Graphics::Capture::GraphicsCaptureSession,
    _item: windows::Graphics::Capture::GraphicsCaptureItem,
    frame_seq: std::sync::atomic::AtomicU64,
    last_frame: std::sync::Mutex<Option<std::sync::Arc<WgcFrame>>>,
    staging_cache: std::sync::Mutex<
        Option<(
            u32,
            u32,
            windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
        )>,
    >,
}

#[cfg(windows)]
impl WgcWindowCapturer {
    pub fn open_hwnd(hwnd: u64) -> Result<Self, String> {
        use windows::core::Interface;
        use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
        use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
        use windows::Graphics::DirectX::DirectXPixelFormat;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
        use windows::Win32::Graphics::Direct3D11::{
            D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            D3D11_SDK_VERSION,
        };
        use windows::Win32::Graphics::Dxgi::IDXGIDevice;
        use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
        use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
        use windows::Win32::UI::WindowsAndMessaging::IsIconic;

        if hwnd == 0 {
            return Err("WGC requires a non-zero HWND".into());
        }
        if !is_wgc_supported() {
            return Err("Windows.Graphics.Capture is not supported on this OS".into());
        }
        let win_hwnd = HWND(hwnd as usize as *mut std::ffi::c_void);
        // SAFETY: `IsIconic` safely validates `win_hwnd` and returns `FALSE` for non-minimized/invalid handles.
        if unsafe { IsIconic(win_hwnd) }.as_bool() {
            return Err(format!(
                "WGC target HWND 0x{hwnd:X} is minimized (IsIconic=true)"
            ));
        }

        let mut d3d_device: Option<ID3D11Device> = None;
        let mut d3d_context: Option<ID3D11DeviceContext> = None;
        // SAFETY: Creates a hardware `ID3D11Device` + `ID3D11DeviceContext` with `BGRA_SUPPORT` into stack `Option` out-pointers.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                Some(&mut d3d_context),
            )
        }
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;

        let d3d_device =
            d3d_device.ok_or_else(|| "D3D11CreateDevice returned null device".to_string())?;
        let d3d_context =
            d3d_context.ok_or_else(|| "D3D11CreateDevice returned null context".to_string())?;
        let dxgi_device: IDXGIDevice = d3d_device
            .cast()
            .map_err(|e| format!("IDXGIDevice cast: {e}"))?;
        // SAFETY: `dxgi_device` is a valid COM interface cast from `d3d_device`.
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
            .map_err(|e| format!("CreateDirect3D11DeviceFromDXGIDevice: {e}"))?;
        let winrt_device: IDirect3DDevice = inspectable
            .cast()
            .map_err(|e| format!("IDirect3DDevice cast: {e}"))?;

        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| format!("IGraphicsCaptureItemInterop factory: {e}"))?;
        // SAFETY: `hwnd` is non-zero; `CreateForWindow` returns a WinRT `HRESULT` error if `hwnd` is not a capturable top-level window.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(win_hwnd) }
            .map_err(|e| format!("CreateForWindow(0x{hwnd:X}): {e}"))?;

        let size = item.Size().map_err(|e| format!("item.Size: {e}"))?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(format!(
                "WGC capture item for HWND 0x{hwnd:X} has non-positive size ({}x{})",
                size.Width, size.Height
            ));
        }
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            WGC_FRAME_POOL_BUFFERS,
            size,
        )
        .map_err(|e| format!("CreateFreeThreaded: {e}"))?;
        let session = frame_pool
            .CreateCaptureSession(&item)
            .map_err(|e| format!("CreateCaptureSession: {e}"))?;
        // Leave the mouse pointer out of frames: readers see the game's pixels only. A pointer
        // left on the Bedrock death screen's Respawn button hid "PA" and OCR read "RESVWN"
        // (P-35, 2026-12-09). Best effort: older Windows builds without the property keep it.
        let _ = session.SetIsCursorCaptureEnabled(false);
        session
            .StartCapture()
            .map_err(|e| format!("StartCapture: {e}"))?;

        Ok(Self {
            d3d_device,
            d3d_context,
            frame_pool,
            session,
            _item: item,
            frame_seq: std::sync::atomic::AtomicU64::new(0),
            last_frame: std::sync::Mutex::new(None),
            staging_cache: std::sync::Mutex::new(None),
        })
    }

    /// Returns a shared `Arc<WgcFrame>` handle to the most recently captured usable frame in `O(1)`
    /// without cloning the underlying multi-megabyte BGRA8 buffer.
    pub fn latest_cached_shared_frame(&self) -> Option<std::sync::Arc<WgcFrame>> {
        self.last_frame
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(std::sync::Arc::clone))
    }

    /// Returns a clone of the most recently captured usable frame without polling WGC.
    pub fn latest_cached_frame(&self) -> Option<WgcFrame> {
        self.latest_cached_shared_frame().map(|f| (*f).clone())
    }

    /// Non-blocking single attempt to grab the next available WGC frame into a shared
    /// `Arc<WgcFrame>`, reusing a persistent D3D11 staging texture across frames of identical
    /// dimensions and avoiding the `14+ MiB` `Vec::clone` into `last_frame`.
    pub fn try_grab_shared_frame(&self) -> Result<Option<std::sync::Arc<WgcFrame>>, String> {
        use std::sync::atomic::Ordering;
        use windows::core::Interface;
        use windows::Win32::Graphics::Direct3D11::{
            ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
        };
        use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;

        let frame = match self.frame_pool.TryGetNextFrame() {
            Ok(f) => f,
            // WinRT returns S_OK (HRESULT 0) with a null pointer when the pool has no frame yet;
            // any non-zero HRESULT is a real capture/device error and must not be masked.
            Err(e) if e.code().0 == 0 => return Ok(None),
            Err(e) => return Err(format!("TryGetNextFrame: {e}")),
        };
        let frame_timestamp_ms = frame
            .SystemRelativeTime()
            .ok()
            .map(|ts| (ts.Duration.max(0) as u64) / 10_000)
            .unwrap_or(0);
        let surface = frame.Surface().map_err(|e| format!("frame.Surface: {e}"))?;
        let access: IDirect3DDxgiInterfaceAccess = surface
            .cast()
            .map_err(|e| format!("IDirect3DDxgiInterfaceAccess cast: {e}"))?;
        // SAFETY: `GetInterface::<ID3D11Texture2D>` queries the typed COM IID backing `surface`.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }
            .map_err(|e| format!("GetInterface(ID3D11Texture2D): {e}"))?;

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `texture` is a valid `ID3D11Texture2D` from the active WGC frame surface.
        unsafe { texture.GetDesc(&mut desc) };
        let width = desc.Width;
        let height = desc.Height;
        if width == 0 || height == 0 {
            let _ = frame.Close();
            return Ok(None);
        }

        let mut staging_guard = self.staging_cache.lock().unwrap_or_else(|e| e.into_inner());
        let needs_alloc = match staging_guard.as_ref() {
            Some((cw, ch, _)) => *cw != width || *ch != height,
            None => true,
        };
        if needs_alloc {
            let mut staging_desc = desc;
            staging_desc.Usage = D3D11_USAGE_STAGING;
            staging_desc.BindFlags = 0;
            staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            staging_desc.MiscFlags = 0;

            let mut created: Option<ID3D11Texture2D> = None;
            // SAFETY: `staging_desc` matches `texture` dimensions with `D3D11_USAGE_STAGING | D3D11_CPU_ACCESS_READ`.
            unsafe {
                self.d3d_device
                    .CreateTexture2D(&staging_desc, None, Some(&mut created))
            }
            .map_err(|e| format!("CreateTexture2D(staging): {e}"))?;
            let tex = created.ok_or_else(|| "staging texture null".to_string())?;
            *staging_guard = Some((width, height, tex));
        }
        let Some((_, _, ref staging_ref)) = *staging_guard else {
            return Err("staging texture cache unexpectedly empty".into());
        };
        let staging = staging_ref.clone();
        drop(staging_guard);

        // SAFETY: `staging` and `texture` share identical dimensions and BGRA8 format on `self.d3d_device`.
        unsafe {
            self.d3d_context.CopyResource(&staging, &texture);
        }

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `staging` is `D3D11_USAGE_STAGING` with `CPU_ACCESS_READ`; unmapped immediately after row copy.
        unsafe {
            self.d3d_context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|e| format!("Map(staging): {e}"))?;

        let row_bytes = (width as usize) * 4;
        let mut bgra = vec![0u8; row_bytes * (height as usize)];
        let src_ptr = mapped.pData as *const u8;
        let pitch = mapped.RowPitch as usize;
        for y in 0..(height as usize) {
            let dst_off = y * row_bytes;
            let src_off = y * pitch;
            // SAFETY: `src_ptr` is mapped for `height` rows of `pitch >= row_bytes`; `bgra` is non-overlapping.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    src_ptr.add(src_off),
                    bgra.as_mut_ptr().add(dst_off),
                    row_bytes,
                );
            }
        }
        // SAFETY: Balances the `Map` call above before `staging` is dropped.
        unsafe {
            self.d3d_context.Unmap(&staging, 0);
        }
        let _ = frame.Close();

        let seq = self.frame_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let captured = WgcFrame {
            width,
            height,
            bgra,
            frame_seq: seq,
            frame_timestamp_ms,
        };
        if !captured.is_usable() {
            return Ok(None);
        }
        let shared = std::sync::Arc::new(captured);
        if let Ok(mut guard) = self.last_frame.lock() {
            *guard = Some(std::sync::Arc::clone(&shared));
        }
        Ok(Some(shared))
    }

    /// Non-blocking single attempt to grab the next available WGC frame as an owned [`WgcFrame`].
    pub fn try_grab_frame(&self) -> Result<Option<WgcFrame>, String> {
        self.try_grab_shared_frame().map(|opt| {
            opt.map(|arc| std::sync::Arc::try_unwrap(arc).unwrap_or_else(|a| (*a).clone()))
        })
    }

    /// Waits boundedly (up to `timeout_ms`, capped at [`MAX_WGC_WAIT_MS`]) for the next usable
    /// WGC frame, polling every [`WGC_FRAME_POLL_INTERVAL_MS`]. Returns `(Some(frame), waited_ms)`
    /// as soon as a usable frame arrives, or `(None, waited_ms)` if the timeout expires.
    pub fn grab_frame_with_timeout(
        &self,
        timeout_ms: u64,
    ) -> Result<(Option<WgcFrame>, u64), String> {
        let mut waited_ms = 0u64;
        if let Some(frame) = self.try_grab_frame()? {
            return Ok((Some(frame), waited_ms));
        }
        let max_polls = bounded_wgc_poll_attempts(timeout_ms);
        for _ in 0..max_polls {
            std::thread::sleep(std::time::Duration::from_millis(WGC_FRAME_POLL_INTERVAL_MS));
            waited_ms = waited_ms.saturating_add(WGC_FRAME_POLL_INTERVAL_MS);
            if let Some(frame) = self.try_grab_frame()? {
                return Ok((Some(frame), waited_ms));
            }
        }
        Ok((None, waited_ms))
    }

    /// Like [`Self::grab_frame_with_timeout`], but the frame is guaranteed to be presented after
    /// this call: every frame already queued in the pool is closed unread first.
    ///
    /// Why: `TryGetNextFrame` returns the *oldest* queued frame, and a full pool drops new ones,
    /// so after any pause in reading, the "next" frame can be seconds old. Live on 2026-12-08
    /// (MC-TRAIN-S1-20261208) a before/after pair around a 1 s `W` hold were both such leftovers:
    /// pixel-identical while the player actually walked off a ledge. Grading an action from
    /// frames needs this method; callers that only want "some recent frame" can keep the old one.
    pub fn grab_fresh_frame_with_timeout(
        &self,
        timeout_ms: u64,
    ) -> Result<(Option<WgcFrame>, u64), String> {
        self.drain_pool()?;
        self.grab_frame_with_timeout(timeout_ms)
    }

    /// Discards every frame waiting in the pool, so the next frame taken was presented after
    /// this call. A trial burst drains at the press: without it the first two burst frames
    /// were countdown leftovers about a second older than the rest (P-48, 2026-12-09).
    pub fn drain_pool(&self) -> Result<(), String> {
        // The pool holds WGC_FRAME_POOL_BUFFERS frames at most; the bound only guards a pool
        // that refills faster than it is drained.
        for _ in 0..=WGC_FRAME_POOL_BUFFERS * 2 {
            match self.frame_pool.TryGetNextFrame() {
                Ok(f) => {
                    let _ = f.Close();
                }
                // S_OK with a null frame: the pool is empty.
                Err(e) if e.code().0 == 0 => break,
                Err(e) => return Err(format!("TryGetNextFrame: {e}")),
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for WgcWindowCapturer {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}

/// WGC-primary, GDI-fallback [`crate::ScreenCapturer`] unifying the live FFI handle
/// (`maelstrom_create_live`) onto `Windows.Graphics.Capture` (`PROP-WIN-EDGE-01`, `PROP-CAPTURE-01`).
///
/// Automatically recreates the WGC session when `hwnd` swaps (borderless/fullscreen recreate)
/// or when D3D11 reports device-lost, and falls back to [`crate::WinScreenCapturer`] when the
/// initial asynchronous WGC frame has not yet arrived.
#[cfg(windows)]
pub struct WgcOrGdiScreenCapturer {
    session_cache: std::sync::Mutex<Option<(u64, WgcWindowCapturer)>>,
    gdi_fallback: crate::WinScreenCapturer,
}

#[cfg(windows)]
impl Default for WgcOrGdiScreenCapturer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl WgcOrGdiScreenCapturer {
    /// Creates an idle WGC-first capturer that binds lazily on first `capture_client_area(hwnd)`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            session_cache: std::sync::Mutex::new(None),
            gdi_fallback: crate::WinScreenCapturer,
        }
    }
}

#[cfg(windows)]
impl crate::ScreenCapturer for WgcOrGdiScreenCapturer {
    fn capture_client_area(&self, hwnd: u64) -> Result<Vec<u8>, crate::PlatformError> {
        if hwnd != 0 && is_wgc_supported() {
            if let Ok(mut guard) = self.session_cache.lock() {
                let needs_open = match guard.as_ref() {
                    Some((cached_hwnd, _)) => *cached_hwnd != hwnd,
                    None => true,
                };
                if needs_open {
                    *guard = WgcWindowCapturer::open_hwnd(hwnd).ok().map(|c| (hwnd, c));
                }
                if let Some((_, ref capturer)) = *guard {
                    match capturer.try_grab_frame() {
                        Ok(Some(frame)) => return Ok(frame.bgra),
                        Ok(None) => {}
                        Err(_) => {
                            // Device-lost or closed window: drop cached pool so next tick recreates cleanly.
                            *guard = None;
                        }
                    }
                }
            }
        }
        self.gdi_fallback.capture_client_area(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgc_support_probe_and_zero_hwnd_fail_closed() {
        #[cfg(windows)]
        {
            assert!(is_wgc_supported());
            assert!(WgcWindowCapturer::open_hwnd(0).is_err());
        }
    }

    #[test]
    fn wgc_frame_usability_and_bounded_poll_attempts_fail_closed() {
        let empty = WgcFrame {
            width: 0,
            height: 0,
            bgra: Vec::new(),
            frame_seq: 1,
            frame_timestamp_ms: 100,
        };
        assert!(!empty.is_usable());

        let short_buf = WgcFrame {
            width: 4,
            height: 4,
            bgra: vec![0u8; 16],
            frame_seq: 2,
            frame_timestamp_ms: 100,
        };
        assert!(!short_buf.is_usable());

        let good = WgcFrame {
            width: 4,
            height: 4,
            bgra: vec![0u8; 4 * 4 * 4],
            frame_seq: 3,
            frame_timestamp_ms: 116,
        };
        assert!(good.is_usable());

        assert_eq!(bounded_wgc_poll_attempts(0), 0);
        assert_eq!(bounded_wgc_poll_attempts(1), 1);
        assert_eq!(
            bounded_wgc_poll_attempts(DEFAULT_WGC_FIRST_FRAME_WAIT_MS),
            DEFAULT_WGC_FIRST_FRAME_WAIT_MS.div_ceil(WGC_FRAME_POLL_INTERVAL_MS)
        );
        // Oversized caller timeout clamps strictly to MAX_WGC_WAIT_MS.
        assert_eq!(
            bounded_wgc_poll_attempts(999_999),
            MAX_WGC_WAIT_MS.div_ceil(WGC_FRAME_POLL_INTERVAL_MS)
        );
    }
}
