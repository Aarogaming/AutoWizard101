//! `tray_host`: Native Win32 system tray (`Shell_NotifyIconW`) state & RAII guard,
//! replacing `ProjectMaelstrom.Utilities.MaelstromTrayHost` (`NotifyIcon`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.ui.tray",
        inputs: &["tray-status"],
        outputs: &["tray-actions"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Idle,
    Observing,
    Paused,
    Stopped,
    RecoveryHold,
}

impl TrayStatus {
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Idle => "Maelstrom (Idle)",
            Self::Observing => "Maelstrom (Observing - Read-Only)",
            Self::Paused => "Maelstrom (Paused)",
            Self::Stopped => "Maelstrom (Stopped)",
            Self::RecoveryHold => "Maelstrom (Input Recovery Required)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMenuAction {
    OpenStudio,
    TogglePause,
    HardStop,
    Quit,
}

/// Formats a UTF-16 null-terminated tooltip fitting `NOTIFYICONDATAW.szTip` (`128` code units).
pub fn encode_tray_tooltip_utf16(text: &str) -> [u16; 128] {
    let mut buf = [0u16; 128];
    for (dst, unit) in buf.iter_mut().take(127).zip(text.encode_utf16()) {
        *dst = unit;
    }
    buf
}

/// RAII Win32 `Shell_NotifyIconW` registration bound to an owner HWND.
#[cfg(windows)]
pub struct Win32TrayIcon {
    hwnd: windows::Win32::Foundation::HWND,
    uid: u32,
    registered: bool,
}

#[cfg(windows)]
impl Win32TrayIcon {
    pub fn register(hwnd: u64, uid: u32, status: TrayStatus) -> Result<Self, String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_TIP, NIM_ADD, NOTIFYICONDATAW};

        if hwnd == 0 {
            return Err("tray icon requires a non-zero owner HWND".into());
        }
        let hwnd_val = HWND(hwnd as usize as *mut std::ffi::c_void);
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd_val,
            uID: uid,
            uFlags: NIF_TIP,
            szTip: encode_tray_tooltip_utf16(status.tooltip()),
            ..Default::default()
        };
        // SAFETY: `NOTIFYICONDATAW` has exact `cbSize` and null-terminated `szTip` (128 UTF-16 units); `hwnd != 0`.
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return Err("Shell_NotifyIconW(NIM_ADD) failed".into());
        }
        Ok(Self {
            hwnd: hwnd_val,
            uid,
            registered: true,
        })
    }

    pub fn update_status(&self, status: TrayStatus) -> Result<(), String> {
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_TIP, NIM_MODIFY, NOTIFYICONDATAW};
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: self.uid,
            uFlags: NIF_TIP,
            szTip: encode_tray_tooltip_utf16(status.tooltip()),
            ..Default::default()
        };
        // SAFETY: `NOTIFYICONDATAW` has exact `cbSize` and valid registered `(hwnd, uid)` pair.
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
            return Err("Shell_NotifyIconW(NIM_MODIFY) failed".into());
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for Win32TrayIcon {
    fn drop(&mut self) {
        if self.registered {
            use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
            let data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: self.uid,
                ..Default::default()
            };
            // SAFETY: Stack-allocated `NOTIFYICONDATAW` with exact `cbSize` removes our registered tray icon on `Drop`.
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        }
    }
}

/// Cross-platform tray controller managing `TrayStatus` and optional `Win32TrayIcon`.
#[derive(Default)]
pub struct TrayHostController {
    status: TrayStatus,
    #[cfg(windows)]
    icon: Option<Win32TrayIcon>,
}

impl Default for TrayStatus {
    fn default() -> Self {
        Self::Idle
    }
}

impl TrayHostController {
    pub fn status(&self) -> TrayStatus {
        self.status
    }

    pub fn sync_hwnd(&mut self, hwnd: u64, status: TrayStatus) -> Result<(), String> {
        self.status = status;
        #[cfg(windows)]
        {
            if hwnd == 0 {
                return Err("tray icon requires non-zero HWND".into());
            }
            if let Some(ref icon) = self.icon {
                icon.update_status(status)?;
            } else {
                self.icon = Some(Win32TrayIcon::register(hwnd, 1, status)?);
            }
        }
        #[cfg(not(windows))]
        let _ = hwnd;
        Ok(())
    }

    pub fn clear(&mut self) {
        #[cfg(windows)]
        {
            self.icon = None;
        }
        self.status = TrayStatus::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_tooltip_encodes_null_terminated_and_rejects_zero_hwnd() {
        let encoded = encode_tray_tooltip_utf16(TrayStatus::RecoveryHold.tooltip());
        assert_eq!(encoded[127], 0);
        assert!(String::from_utf16_lossy(&encoded).contains("Input Recovery Required"));

        #[cfg(windows)]
        assert!(Win32TrayIcon::register(0, 1, TrayStatus::Idle).is_err());

        let mut ctrl = TrayHostController::default();
        assert_eq!(ctrl.status(), TrayStatus::Idle);
        #[cfg(windows)]
        assert!(ctrl.sync_hwnd(0, TrayStatus::Observing).is_err());
        assert_eq!(ctrl.status(), TrayStatus::Observing);
    }
}
