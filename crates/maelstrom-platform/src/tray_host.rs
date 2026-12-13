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

/// Receipt emitted by [`stage_verified_shadow_runner`] (`PROP-TRAY-SUPERVISOR-01`) when staging a
/// SHA-256-verified shadow copy of `maelstrom-runner.exe` so `cargo build --release` never contends
/// with a locked running `--serve-pipe` PE image.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShadowRunnerStageReceipt {
    /// Destination path (`maelstrom-runner-live.exe`, or `maelstrom-runner-next.exe` when the live
    /// slot is currently held open by the resident supervisor).
    pub shadow_exe_path: std::path::PathBuf,
    /// Verified lowercase 64-hex SHA-256 digest of the staged binary.
    pub sha256_hex: String,
    /// File size in bytes.
    pub bytes_copied: u64,
    /// `true` when staged to `maelstrom-runner-next.exe` for cutover on quiescent restart.
    pub deferred_to_next_slot: bool,
}

/// Verifies `source_exe`'s SHA-256 digest (against `expected_sha256` when supplied) and atomically
/// stages it into `shadow_dir/maelstrom-runner-live.exe` (falling back cleanly to
/// `maelstrom-runner-next.exe` if the OS reports `maelstrom-runner-live.exe` is currently mapped).
pub fn stage_verified_shadow_runner(
    source_exe: &std::path::Path,
    shadow_dir: &std::path::Path,
    expected_sha256: Option<&str>,
) -> Result<ShadowRunnerStageReceipt, String> {
    let bytes = std::fs::read(source_exe)
        .map_err(|e| format!("read source runner '{}': {e}", source_exe.display()))?;
    if bytes.is_empty() {
        return Err("refusing to stage empty runner binary".into());
    }
    let actual_hex = maelstrom_core::virtual_patch::sha256_hex(&bytes);

    if let Some(expected) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        if !actual_hex.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "runner SHA-256 mismatch: expected {expected}, actual {actual_hex}"
            ));
        }
    }

    std::fs::create_dir_all(shadow_dir)
        .map_err(|e| format!("create shadow dir '{}': {e}", shadow_dir.display()))?;
    let tmp_path = shadow_dir.join("maelstrom-runner-stage.tmp");
    std::fs::write(&tmp_path, &bytes)
        .map_err(|e| format!("write staging tmp '{}': {e}", tmp_path.display()))?;

    let live_path = shadow_dir.join("maelstrom-runner-live.exe");
    match std::fs::rename(&tmp_path, &live_path) {
        Ok(()) => Ok(ShadowRunnerStageReceipt {
            shadow_exe_path: live_path,
            sha256_hex: actual_hex,
            bytes_copied: bytes.len() as u64,
            deferred_to_next_slot: false,
        }),
        Err(_) => {
            let next_path = shadow_dir.join("maelstrom-runner-next.exe");
            std::fs::rename(&tmp_path, &next_path)
                .map_err(|e| format!("stage shadow runner '{}': {e}", next_path.display()))?;
            Ok(ShadowRunnerStageReceipt {
                shadow_exe_path: next_path,
                sha256_hex: actual_hex,
                bytes_copied: bytes.len() as u64,
                deferred_to_next_slot: true,
            })
        }
    }
}

/// Filename of the per-user Startup-folder launcher. Deliberately not a scheduled task:
/// Windows Task Scheduler is a hard owner boundary (`AGENTS.md`, `OPERATIONS_GUIDE.md:11`).
pub const STARTUP_SCRIPT_NAME: &str = "maelstrom-rust-tray.cmd";

/// Inputs required to render the logon launcher. Paths are injected; no environment is read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupLaunchSpec<'a> {
    pub runner_exe: &'a std::path::Path,
    pub data_root: &'a std::path::Path,
    pub games_dir: &'a std::path::Path,
    pub stop_file: &'a std::path::Path,
    /// Whether the host should attach the low-level input hooks at startup.
    pub with_ll_hooks: bool,
}

/// Quotes one path for a `.cmd` launcher and rejects characters the command interpreter would
/// interpret (`"`, `%`, `!`, CR/LF). Fails closed rather than emitting an injectable command.
fn checked_startup_path(path: &std::path::Path, label: &str) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{label} must be UTF-8"))?;
    if text.is_empty() {
        return Err(format!("{label} must not be empty"));
    }
    if text
        .chars()
        .any(|c| matches!(c, '"' | '%' | '!' | '\r' | '\n'))
    {
        return Err(format!(
            "{label} contains command-interpreter metacharacters"
        ));
    }
    Ok(text.to_string())
}

/// Renders the logon command. `start "" /min` keeps the host in the owner's interactive
/// `WinSta0\Default` session without opening a visible console window.
#[must_use]
pub fn render_startup_script(spec: &StartupLaunchSpec<'_>) -> Result<String, String> {
    let exe = checked_startup_path(spec.runner_exe, "runner_exe")?;
    let data = checked_startup_path(spec.data_root, "data_root")?;
    let games = checked_startup_path(spec.games_dir, "games_dir")?;
    let stop = checked_startup_path(spec.stop_file, "stop_file")?;
    let hooks = if spec.with_ll_hooks {
        " --with-ll-hooks"
    } else {
        ""
    };
    Ok(format!(
        "@echo off\r\nstart \"\" /min \"{exe}\" --serve-pipe \"{data}\" --games-dir \"{games}\" --stop-file \"{stop}\"{hooks}\r\n"
    ))
}

/// Canonical Startup-folder script path for a supplied startup directory.
#[must_use]
pub fn startup_script_path(startup_dir: &std::path::Path) -> std::path::PathBuf {
    startup_dir.join(STARTUP_SCRIPT_NAME)
}

/// True only when the installed script is byte-identical to the rendered spec.
#[must_use]
pub fn startup_script_matches(path: &std::path::Path, expected: &str) -> bool {
    std::fs::read_to_string(path).map_or(false, |actual| actual == expected)
}

/// Result of installing the logon launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupInstallOutcome {
    Installed,
    AlreadyIdentical,
}

/// Writes the Startup-folder launcher. A differing existing script is refused unless
/// `replace_mismatch` is explicitly set, so another agent's launcher is never silently replaced.
pub fn install_startup_script(
    startup_dir: &std::path::Path,
    spec: &StartupLaunchSpec<'_>,
    replace_mismatch: bool,
) -> Result<(std::path::PathBuf, StartupInstallOutcome), String> {
    let expected = render_startup_script(spec)?;
    std::fs::create_dir_all(startup_dir)
        .map_err(|e| format!("create startup dir '{}': {e}", startup_dir.display()))?;
    let path = startup_script_path(startup_dir);
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if existing == expected {
            return Ok((path, StartupInstallOutcome::AlreadyIdentical));
        }
        if !replace_mismatch {
            return Err(format!(
                "refusing to replace differing startup script '{}'; pass --replace explicitly",
                path.display()
            ));
        }
    }
    std::fs::write(&path, &expected)
        .map_err(|e| format!("write startup script '{}': {e}", path.display()))?;
    Ok((path, StartupInstallOutcome::Installed))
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

    #[test]
    fn stage_verified_shadow_runner_verifies_sha256_and_rejects_tampered_digest() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let src = tmp.path().join("maelstrom-runner.exe");
        std::fs::write(&src, b"MZ-synthetic-runner-payload").expect("write src");

        let bad = stage_verified_shadow_runner(
            &src,
            &tmp.path().join("shadow"),
            Some("0000000000000000000000000000000000000000000000000000000000000000"),
        );
        assert!(bad.is_err(), "tampered digest must fail closed");

        let ok = stage_verified_shadow_runner(&src, &tmp.path().join("shadow"), None)
            .expect("stage clean runner");
        assert!(ok.shadow_exe_path.exists());
        assert_eq!(ok.bytes_copied, 27);
        assert!(!ok.deferred_to_next_slot);

        let exact =
            stage_verified_shadow_runner(&src, &tmp.path().join("shadow"), Some(&ok.sha256_hex))
                .expect("matching sha256 stages");
        assert_eq!(exact.sha256_hex, ok.sha256_hex);
    }
}
