#![deny(missing_docs)]
//! `desktop_uia`: Zero-dependency Tier 1 Win32 desktop control inspector
//! matching `ProjectMaelstrom.Vision.DesktopUiAutomation` (`EnumChildWindows`).
//!
//! Registered as `"platform.desktop.inspect-controls"`: read-only enumeration of child control
//! rectangles, labels, and class names (`Observe` tier; zero focus changes or input dispatch).

use maelstrom_core::data_service::{CallSpec, Capability, CapabilityProvider, ModuleRegistry};
use maelstrom_core::logical_contract::{AttachmentPlane, LogicalKey, LogicalValue, Observation};
use serde::{Deserialize, Serialize};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.desktop.inspect-controls",
        inputs: &["window-handle"],
        outputs: &["control-boxes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.contract.logical-blackboard"],
};

/// Maximum child controls enumerated in one bounded `inspect_child_controls` call.
pub const MAX_INSPECT_CONTROLS: usize = 1024;

/// Axis-aligned pixel rectangle in screen or client coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlRect {
    /// Left X pixel coordinate.
    pub left: i32,
    /// Top Y pixel coordinate.
    pub top: i32,
    /// Right X pixel coordinate.
    pub right: i32,
    /// Bottom Y pixel coordinate.
    pub bottom: i32,
}

/// Metadata and client/screen bounds for one enumerated Win32 child control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopControlBox {
    /// Child window handle (`HWND` cast to `u64`).
    pub handle: u64,
    /// Control window caption (`GetWindowTextW`, up to 255 UTF-16 code units).
    pub text: String,
    /// Win32 class name (`GetClassNameW`, up to 127 UTF-16 code units).
    pub class_name: String,
    /// Screen-space bounding rectangle.
    pub screen_bounds: ControlRect,
    /// Parent-window-relative bounding rectangle.
    pub client_bounds: ControlRect,
    /// Whether `IsWindowVisible` reported true.
    pub visible: bool,
    /// Whether `IsWindowEnabled` reported true.
    pub enabled: bool,
}

/// Request parameters for [`InspectDesktopControls`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InspectControlsRequest {
    /// Non-zero parent window handle (`HWND`).
    pub parent_hwnd: u64,
    /// Bounded control limit (`1..=MAX_INSPECT_CONTROLS`).
    pub max_controls: usize,
}

/// Typed `MasterRegistry` capability contract for `"platform.desktop.inspect-controls"`.
pub struct InspectDesktopControls;

impl Capability for InspectDesktopControls {
    const ID: &'static str = "platform.desktop.inspect-controls";
    type Request<'a> = InspectControlsRequest;
    type Response = Result<Vec<DesktopControlBox>, String>;
}

/// Stateless provider implementing [`InspectDesktopControls`].
pub struct DesktopUiaInspector;

impl CapabilityProvider<InspectDesktopControls> for DesktopUiaInspector {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, req: InspectControlsRequest) -> Result<Vec<DesktopControlBox>, String> {
        if req.parent_hwnd == 0 {
            return Err("parent_hwnd must be non-zero".into());
        }
        if req.max_controls == 0 || req.max_controls > MAX_INSPECT_CONTROLS {
            return Err(format!(
                "max_controls {} outside 1..={MAX_INSPECT_CONTROLS}",
                req.max_controls
            ));
        }
        Ok(inspect_child_controls(req.parent_hwnd, req.max_controls))
    }
}

/// Projects enumerated [`DesktopControlBox`] entries into `Surface`-plane [`Observation`]s.
pub fn controls_to_logical_observations(
    controls: &[DesktopControlBox],
    epoch_generation: u64,
    timestamp_ns: u64,
) -> Result<Vec<Observation>, String> {
    if epoch_generation == 0 {
        return Err("epoch_generation must be >= 1".into());
    }
    let mut out = Vec::with_capacity(controls.len());
    for (idx, ctrl) in controls.iter().enumerate() {
        let key = LogicalKey::new(format!("ui.control.item_{idx}"))?;
        let w = (ctrl.client_bounds.right - ctrl.client_bounds.left).max(0);
        let h = (ctrl.client_bounds.bottom - ctrl.client_bounds.top).max(0);
        out.push(Observation {
            key,
            value: LogicalValue::Rect {
                x: ctrl.client_bounds.left,
                y: ctrl.client_bounds.top,
                w,
                h,
            },
            timestamp_ns,
            plane: AttachmentPlane::Surface,
            source: "maelstrom.uia".into(),
            epoch_generation,
        });
    }
    Ok(out)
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
    use maelstrom_core::data_service::MasterRegistry;

    #[test]
    fn zero_hwnd_and_capability_provider_validate_bounds_and_project_observations() {
        assert!(inspect_child_controls(0, 64).is_empty());

        let mut reg = MasterRegistry::default();
        reg.register(&[&REGISTRY, &maelstrom_core::logical_contract::REGISTRY])
            .unwrap();
        assert!(reg
            .call::<InspectDesktopControls, _>(
                &DesktopUiaInspector,
                InspectControlsRequest {
                    parent_hwnd: 0,
                    max_controls: 16
                }
            )
            .unwrap()
            .is_err());
        assert!(reg
            .call::<InspectDesktopControls, _>(
                &DesktopUiaInspector,
                InspectControlsRequest {
                    parent_hwnd: 0x1234,
                    max_controls: MAX_INSPECT_CONTROLS + 1
                }
            )
            .unwrap()
            .is_err());

        let boxes = vec![DesktopControlBox {
            handle: 101,
            text: "Play".into(),
            class_name: "Button".into(),
            screen_bounds: ControlRect {
                left: 100,
                top: 200,
                right: 220,
                bottom: 240,
            },
            client_bounds: ControlRect {
                left: 10,
                top: 20,
                right: 130,
                bottom: 60,
            },
            visible: true,
            enabled: true,
        }];
        let obs = controls_to_logical_observations(&boxes, 1, 500).unwrap();
        assert_eq!(obs.len(), 1);
        assert_eq!(obs[0].key.as_str(), "ui.control.item_0");
    }
}
