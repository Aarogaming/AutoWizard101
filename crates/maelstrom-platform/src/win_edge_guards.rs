#![deny(missing_docs)]
//! `win_edge_guards`: Windows 11 display, HDR tonemap, DPI, and UIPI privilege preflight guards
//! (`PROP-WIN-EDGE-01`, absorbing `PROP-CAPTURE-01` and `PROP-LIFECYCLE-01` OS-edge checks).
//!
//! Enforces three critical attach-time invariants before live capture or `SendInput` dispatch:
//! 1. **UIPI Elevation Check:** Detects when the target `HWND` belongs to an elevated
//!    (Administrator) process while Maelstrom runs un-elevated, failing closed instead of
//!    silently dropping `SendInput` events.
//! 2. **Per-Window DPI & Client Geometry:** Reads effective logical DPI (`96 = 100%`) and
//!    client dimensions so `hud-calib.json` scales deterministically.
//! 3. **HDR / Wide-Color Detection & `FP16 -> sRGB` Tonemap:** Detects HDR10 / scRGB DXGI
//!    outputs and provides a zero-dep IEEE 754 `FP16` linear-scRGB to 8-bit sRGB `BGRA`
//!    tonemapper so `MeterROI` and templates remain valid under Windows 11 Auto-HDR.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.window.edge-guards",
        inputs: &["window-handle", "hdr-frame"],
        outputs: &["edge-diagnostics", "bgra-frame"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use serde::{Deserialize, Serialize};

/// Attach-time privilege, DPI, and display color-space diagnostic snapshot for a target `HWND`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowEdgeDiagnostics {
    /// Target `HWND` inspected.
    pub hwnd: u64,
    /// Whether the current Maelstrom process holds an elevated token.
    pub self_elevated: bool,
    /// Whether the target window's process holds an elevated token (`None` if unreadable/access-denied).
    pub target_elevated: Option<bool>,
    /// `true` when `SendInput` would be blocked by Windows UIPI (`!self_elevated && target_elevated != Some(false)`).
    pub uipi_blocked: bool,
    /// Effective horizontal DPI (`96` = `100%`, `144` = `150%`).
    pub dpi: u32,
    /// Rounded percentage scale (`100`, `125`, `150`, `200`).
    pub dpi_scale_percent: u32,
    /// Client-area width in physical pixels.
    pub client_width: u32,
    /// Client-area height in physical pixels.
    pub client_height: u32,
    /// `true` if any active DXGI display output reports HDR10 (`G2084`) or >8 bpc wide color.
    pub hdr_display_active: bool,
}

/// Inspects UIPI elevation parity, DPI scale, client bounds, and DXGI HDR status for `hwnd`.
#[cfg(windows)]
#[must_use]
pub fn inspect_window_edge_guards(hwnd: u64) -> WindowEdgeDiagnostics {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
    use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowThreadProcessId};

    let self_elevated = query_process_elevated(
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle valid for the lifetime of the process.
        unsafe { GetCurrentProcess() },
    )
    .unwrap_or(false);

    if hwnd == 0 {
        return WindowEdgeDiagnostics {
            hwnd: 0,
            self_elevated,
            target_elevated: None,
            uipi_blocked: false,
            dpi: 96,
            dpi_scale_percent: 100,
            client_width: 0,
            client_height: 0,
            hdr_display_active: detect_any_hdr_dxgi_output(),
        };
    }

    let target_hwnd = HWND(hwnd as usize as *mut std::ffi::c_void);
    let mut pid: u32 = 0;
    // SAFETY: `pid` is a valid stack out-pointer; `hwnd != 0` was checked above.
    unsafe {
        let _ = GetWindowThreadProcessId(target_hwnd, Some(&mut pid));
    }

    let target_elevated = if pid == 0 {
        None
    } else {
        // SAFETY: Opens `pid` with minimal `PROCESS_QUERY_LIMITED_INFORMATION` and closes immediately.
        unsafe {
            match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(hproc) => {
                    let elev = query_process_elevated(hproc);
                    let _ = CloseHandle(hproc);
                    elev
                }
                Err(_) => {
                    // When an un-elevated process cannot even open `PROCESS_QUERY_LIMITED_INFORMATION`
                    // or its token on a visible window's PID, treat UIPI as blocked unless self is elevated.
                    None
                }
            }
        }
    };

    let uipi_blocked = match target_elevated {
        Some(true) => !self_elevated,
        Some(false) => false,
        None => pid != 0 && !self_elevated,
    };

    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid stack `RECT`.
    let (client_width, client_height) = unsafe {
        if GetClientRect(target_hwnd, &mut rect).is_ok() {
            (
                (rect.right - rect.left).max(0) as u32,
                (rect.bottom - rect.top).max(0) as u32,
            )
        } else {
            (0, 0)
        }
    };

    // SAFETY: `GetDC` / `GetDeviceCaps` / `ReleaseDC` are paired on `target_hwnd`.
    let dpi = unsafe {
        let hdc = GetDC(Some(target_hwnd));
        if hdc.is_invalid() {
            96u32
        } else {
            let px = GetDeviceCaps(Some(hdc), LOGPIXELSX);
            let _ = ReleaseDC(Some(target_hwnd), hdc);
            if px > 0 {
                px as u32
            } else {
                96u32
            }
        }
    };
    let dpi_scale_percent = ((dpi.saturating_mul(100)) + 48) / 96;

    let _ = HANDLE::default();
    WindowEdgeDiagnostics {
        hwnd,
        self_elevated,
        target_elevated,
        uipi_blocked,
        dpi,
        dpi_scale_percent,
        client_width,
        client_height,
        hdr_display_active: detect_any_hdr_dxgi_output(),
    }
}

/// Non-Windows offline baseline returning nominal `96 DPI (100%)`, SDR, non-blocked diagnostics.
#[cfg(not(windows))]
#[must_use]
pub fn inspect_window_edge_guards(hwnd: u64) -> WindowEdgeDiagnostics {
    WindowEdgeDiagnostics {
        hwnd,
        self_elevated: false,
        target_elevated: Some(false),
        uipi_blocked: false,
        dpi: 96,
        dpi_scale_percent: 100,
        client_width: 1280,
        client_height: 720,
        hdr_display_active: false,
    }
}

#[cfg(windows)]
fn query_process_elevated(process: windows::Win32::Foundation::HANDLE) -> Option<bool> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::OpenProcessToken;

    let mut token = HANDLE::default();
    // SAFETY: `process` is a valid open handle or `GetCurrentProcess()`, and `token` is closed before return.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        if ok {
            Some(elevation.TokenIsElevated != 0)
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn detect_any_hdr_dxgi_output() -> bool {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};

    // SAFETY: Read-only DXGI adapter/output enumeration; COM objects release via RAII `Drop`.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return false;
        };
        let mut adapter_idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(adapter_idx) {
            adapter_idx += 1;
            let mut output_idx = 0u32;
            while let Ok(output) = adapter.EnumOutputs(output_idx) {
                output_idx += 1;
                if let Ok(out6) = output.cast::<IDXGIOutput6>() {
                    if let Ok(desc1) = out6.GetDesc1() {
                        if desc1.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                            || desc1.BitsPerColor > 8
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// hot_path
///
/// Decodes an IEEE 754 binary16 (`FP16`) half-precision float into `f32` without heap allocation.
#[must_use]
pub fn f16_bits_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1f);
    let mant = u32::from(bits & 0x03ff);

    let f32_bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            // Subnormal FP16 -> normalized FP32.
            let mut m = mant;
            let mut e = 127u32 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03ff;
            sign | (e << 23) | (m << 13)
        }
    } else if exp == 0x1f {
        // Inf / NaN.
        sign | 0x7f80_0000 | (mant << 13)
    } else {
        // Normalized FP16 (bias 15 -> FP32 bias 127: +112).
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(f32_bits)
}

#[inline]
fn linear_scrgb_channel_to_srgb_u8(linear: f32) -> u8 {
    if !linear.is_finite() || linear <= 0.0 {
        return 0;
    }
    // Preserve exact SDR `[0.0, 1.0]` white (`1.0 == 80 nits`) and clamp overbright HDR
    // specular values (`> 1.0`) cleanly to `1.0` before IEC 61966-2-1 sRGB gamma encoding.
    let mapped = linear.clamp(0.0, 1.0);
    let srgb = if mapped <= 0.003_130_8 {
        mapped * 12.92
    } else {
        1.055 * mapped.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Converts a `DXGI_FORMAT_R16G16B16A16_FLOAT` linear-scRGB buffer (8 bytes/pixel: `R16, G16, B16, A16` LE)
/// into standard SDR `B8G8R8A8_UNORM` sRGB (4 bytes/pixel) for `MeterROI` and template matching.
pub fn tonemap_fp16_scrgb_to_bgra8(rgba16f_le: &[u8]) -> Result<Vec<u8>, String> {
    if rgba16f_le.len() % 8 != 0 {
        return Err(format!(
            "RGBA16F buffer length {} is not a multiple of 8 bytes",
            rgba16f_le.len()
        ));
    }
    let pixel_count = rgba16f_le.len() / 8;
    let mut out = Vec::with_capacity(pixel_count * 4);
    for px in rgba16f_le.chunks_exact(8) {
        let r_lin = f16_bits_to_f32(u16::from_le_bytes([px[0], px[1]]));
        let g_lin = f16_bits_to_f32(u16::from_le_bytes([px[2], px[3]]));
        let b_lin = f16_bits_to_f32(u16::from_le_bytes([px[4], px[5]]));
        let a_lin = f16_bits_to_f32(u16::from_le_bytes([px[6], px[7]]));

        let r = linear_scrgb_channel_to_srgb_u8(r_lin);
        let g = linear_scrgb_channel_to_srgb_u8(g_lin);
        let b = linear_scrgb_channel_to_srgb_u8(b_lin);
        let a = if !a_lin.is_finite() {
            255u8
        } else {
            (a_lin.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        };
        // BGRA8 byte order.
        out.extend_from_slice(&[b, g, r, a]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fp16_decode_and_scrgb_to_bgra8_tonemap_preserve_sdr_and_clamp_hdr() {
        // 0x0000 = 0.0, 0x3C00 = 1.0, 0x4000 = 2.0 (160 nits HDR), 0x3800 = 0.5
        assert!((f16_bits_to_f32(0x0000) - 0.0).abs() < 1e-6);
        assert!((f16_bits_to_f32(0x3C00) - 1.0).abs() < 1e-6);
        assert!((f16_bits_to_f32(0x4000) - 2.0).abs() < 1e-6);

        // One pixel: R = 1.0 (0x3C00), G = 0.0 (0x0000), B = 2.0 HDR (0x4000), A = 1.0 (0x3C00)
        let mut raw = Vec::new();
        raw.extend_from_slice(&0x3C00u16.to_le_bytes()); // R = 1.0 -> 255
        raw.extend_from_slice(&0x0000u16.to_le_bytes()); // G = 0.0 -> 0
        raw.extend_from_slice(&0x4000u16.to_le_bytes()); // B = 2.0 -> clamped 255
        raw.extend_from_slice(&0x3C00u16.to_le_bytes()); // A = 1.0 -> 255

        let bgra = tonemap_fp16_scrgb_to_bgra8(&raw).unwrap();
        assert_eq!(bgra, vec![255, 0, 255, 255]);
        assert!(tonemap_fp16_scrgb_to_bgra8(&[1, 2, 3]).is_err());

        let diag = inspect_window_edge_guards(0);
        assert!(!diag.uipi_blocked);
        assert!(diag.dpi >= 96);
    }
}
