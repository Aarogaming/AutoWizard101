//! `desktop_uia`: Zero-dependency Tier 1 Win32 desktop control inspector
//! matching `ProjectMaelstrom.Vision.DesktopUiAutomation` (`EnumChildWindows`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.desktop.inspect-controls",
        inputs: &["window-handle"],
        outputs: &["control-boxes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopControlBox {
    pub handle: u64,
    pub text: String,
    pub class_name: String,
    pub screen_bounds: ControlRect,
    pub client_bounds: ControlRect,
    pub visible: bool,
    pub enabled: bool,
}

/// Enumerates up to `max_controls` child windows of `parent_hwnd` using Win32 `EnumChildWindows`.
#[cfg(windows)]
pub fn inspect_child_controls(parent_hwnd: u64, max_controls: usize) -> Vec<DesktopControlBox> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClassNameW, GetWindowRect, GetWindowTextW, IsWindowVisible,
    };

    if parent_hwnd == 0 || max_controls == 0 {
        return Vec::new();
    }
    let parent = HWND(parent_hwnd as usize as *mut std::ffi::c_void);
    let mut parent_rect = RECT::default();
    // SAFETY: `parent_rect` is a valid stack `RECT` out-parameter; invalid `parent` returns `Err`.
    if unsafe { GetWindowRect(parent, &mut parent_rect) }.is_err() {
        return Vec::new();
    }

    struct EnumState {
        controls: Vec<DesktopControlBox>,
        max_controls: usize,
        parent_left: i32,
        parent_top: i32,
    }

    // SAFETY: Synchronous `EnumChildWindows` callback; `lparam` points exclusively to stack-allocated `state`
    // for the duration of `EnumChildWindows`, and fixed UTF-16 stack buffers bound `GetWindowTextW`/`GetClassNameW`.
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam.0 as *mut EnumState);
        if state.controls.len() >= state.max_controls {
            return BOOL(0);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return BOOL(1);
        }
        let mut text_buf = [0u16; 256];
        let text_len = GetWindowTextW(hwnd, &mut text_buf);
        let text = if text_len > 0 {
            String::from_utf16_lossy(&text_buf[..text_len as usize])
        } else {
            String::new()
        };
        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(hwnd, &mut class_buf);
        let class_name = if class_len > 0 {
            String::from_utf16_lossy(&class_buf[..class_len as usize])
        } else {
            String::new()
        };

        state.controls.push(DesktopControlBox {
            handle: hwnd.0 as usize as u64,
            text,
            class_name,
            screen_bounds: ControlRect {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            client_bounds: ControlRect {
                left: rect.left - state.parent_left,
                top: rect.top - state.parent_top,
                right: rect.right - state.parent_left,
                bottom: rect.bottom - state.parent_top,
            },
            visible: IsWindowVisible(hwnd).as_bool(),
            enabled: IsWindowEnabled(hwnd).as_bool(),
        });
        BOOL(1)
    }

    let mut state = EnumState {
        controls: Vec::new(),
        max_controls,
        parent_left: parent_rect.left,
        parent_top: parent_rect.top,
    };
    // SAFETY: `EnumChildWindows` invokes `callback` synchronously on the current thread while `state` is live.
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(callback),
            LPARAM(&mut state as *mut EnumState as isize),
        );
    }
    state.controls
}

#[cfg(not(windows))]
pub fn inspect_child_controls(_parent_hwnd: u64, _max_controls: usize) -> Vec<DesktopControlBox> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_hwnd_returns_empty_safely() {
        assert!(inspect_child_controls(0, 64).is_empty());
    }
}
