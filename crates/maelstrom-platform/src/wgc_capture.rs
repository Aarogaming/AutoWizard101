//! `wgc_capture`: Native Windows.Graphics.Capture (WGC) + D3D11 staging readback
//! (`PROP-CAPTURE-01`), replacing C#'s `WindowObserver.cs` / `WorkspaceCapture.cs`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgcFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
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

/// Bounded Windows.Graphics.Capture session for a single `HWND`, with D3D11 CPU staging readback.
#[cfg(windows)]
pub struct WgcWindowCapturer {
    d3d_device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    d3d_context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    frame_pool: windows::Graphics::Capture::Direct3D11CaptureFramePool,
    session: windows::Graphics::Capture::GraphicsCaptureSession,
    _item: windows::Graphics::Capture::GraphicsCaptureItem,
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

        if hwnd == 0 {
            return Err("WGC requires a non-zero HWND".into());
        }
        if !is_wgc_supported() {
            return Err("Windows.Graphics.Capture is not supported on this OS".into());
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
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(HWND(hwnd as usize as *mut std::ffi::c_void)) }
                .map_err(|e| format!("CreateForWindow(0x{hwnd:X}): {e}"))?;

        let size = item.Size().map_err(|e| format!("item.Size: {e}"))?;
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            1,
            size,
        )
        .map_err(|e| format!("CreateFreeThreaded: {e}"))?;
        let session = frame_pool
            .CreateCaptureSession(&item)
            .map_err(|e| format!("CreateCaptureSession: {e}"))?;
        session
            .StartCapture()
            .map_err(|e| format!("StartCapture: {e}"))?;

        Ok(Self {
            d3d_device,
            d3d_context,
            frame_pool,
            session,
            _item: item,
        })
    }

    /// Attempts to grab the next available WGC frame and copy it to CPU BGRA8 memory.
    pub fn try_grab_frame(&self) -> Result<Option<WgcFrame>, String> {
        use windows::core::Interface;
        use windows::Win32::Graphics::Direct3D11::{
            ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
        };
        use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;

        let frame = match self.frame_pool.TryGetNextFrame() {
            Ok(f) => f,
            Err(_) => return Ok(None),
        };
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

        let mut staging_desc = desc;
        staging_desc.Usage = D3D11_USAGE_STAGING;
        staging_desc.BindFlags = 0;
        staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        staging_desc.MiscFlags = 0;

        let mut staging: Option<ID3D11Texture2D> = None;
        // SAFETY: `staging_desc` matches `texture` dimensions with `D3D11_USAGE_STAGING | D3D11_CPU_ACCESS_READ`.
        unsafe {
            self.d3d_device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
        }
        .map_err(|e| format!("CreateTexture2D(staging): {e}"))?;
        let staging = staging.ok_or_else(|| "staging texture null".to_string())?;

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

        Ok(Some(WgcFrame {
            width,
            height,
            bgra,
        }))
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
}
