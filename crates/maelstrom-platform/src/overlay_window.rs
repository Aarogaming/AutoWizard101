//! `overlay_window`: Layered window host and surface presentation for W101 Secondary Deckbook Overlay.
//!
//! # Architecture & Safety (`W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. `OverlayWindowBackend` Trait:
//!    - Defines a platform-independent abstraction for transparent, non-activating layered window surfaces.
//!    - Supports deterministic offline simulation via `MockOverlayWindow` and live native presentation
//!      via `Win32LayeredWindow`.
//! 2. `DeckbookOverlayManager`:
//!    - Unifies `DeckbookOverlayCoordinator`, `OverlayFrameBuffer`, `SoftwareOverlayRenderer`,
//!      and `OverlayWindowBackend`.
//!    - Manages double-buffering, rendering invalidation, and interactive click dispatch.
//! 3. Native Win32 Non-Activating Layered Window:
//!    - Built strictly under `WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`
//!      to ensure that clicking and inspecting overlay controls never steals focus from `WizardGraphicalClient.exe`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.overlay.window",
        inputs: &["pixel-buffer", "bounds"],
        outputs: &["layered-window"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::deckbook_overlay::{DeckbookOverlayCoordinator, DeckbookOverlayEvent, PhysicalRect};
use crate::overlay_renderer::{OverlayFrameBuffer, SoftwareOverlayRenderer};
use crate::PlatformError;

/// Platform-independent abstraction for presenting a transparent, layered overlay window.
pub trait OverlayWindowBackend: Send + Sync {
    /// Returns whether the overlay window is currently visible on screen.
    fn is_visible(&self) -> bool;

    /// Returns the current physical screen rectangle of the overlay window.
    fn bounds(&self) -> PhysicalRect;

    /// Displays the window at the specified screen bounds.
    fn show(&mut self, bounds: PhysicalRect) -> Result<(), PlatformError>;

    /// Hides the window.
    fn hide(&mut self) -> Result<(), PlatformError>;

    /// Updates the window surface with a new 32-bit BGRA framebuffer.
    fn update_surface(
        &mut self,
        bounds: PhysicalRect,
        framebuffer: &OverlayFrameBuffer,
    ) -> Result<(), PlatformError>;
}

/// Mock implementation of `OverlayWindowBackend` for offline testing and deterministic verification.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MockOverlayWindow {
    pub visible: bool,
    pub bounds: PhysicalRect,
    pub update_count: usize,
    pub last_frame_size: (u32, u32),
    pub last_frame_bytes: usize,
}

impl MockOverlayWindow {
    pub fn new() -> Self {
        Self::default()
    }
}

impl OverlayWindowBackend for MockOverlayWindow {
    fn is_visible(&self) -> bool {
        self.visible
    }

    fn bounds(&self) -> PhysicalRect {
        self.bounds
    }

    fn show(&mut self, bounds: PhysicalRect) -> Result<(), PlatformError> {
        self.visible = true;
        self.bounds = bounds;
        Ok(())
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        self.visible = false;
        Ok(())
    }

    fn update_surface(
        &mut self,
        bounds: PhysicalRect,
        framebuffer: &OverlayFrameBuffer,
    ) -> Result<(), PlatformError> {
        self.visible = true;
        self.bounds = bounds;
        self.update_count += 1;
        self.last_frame_size = (framebuffer.width, framebuffer.height);
        self.last_frame_bytes = framebuffer.pixels.len();
        Ok(())
    }
}

/// Native Win32 Layered Window implementation.
#[cfg(windows)]
pub struct Win32LayeredWindow {
    hwnd: Option<windows::Win32::Foundation::HWND>,
    visible: bool,
    bounds: PhysicalRect,
    hdc_mem: Option<windows::Win32::Graphics::Gdi::HDC>,
    hbitmap: Option<windows::Win32::Graphics::Gdi::HBITMAP>,
    old_hbitmap: Option<windows::Win32::Graphics::Gdi::HGDIOBJ>,
    allocated_size: (u32, u32),
}

// SAFETY: Win32 `HWND`/`HDC`/`HBITMAP` handles inside `Win32LayeredWindow` are exclusively accessed
// through `&mut self` (or `Drop`) and Win32 User32/GDI handle values are process-global tokens.
#[cfg(windows)]
unsafe impl Send for Win32LayeredWindow {}
#[cfg(windows)]
unsafe impl Sync for Win32LayeredWindow {}

#[cfg(windows)]
impl Win32LayeredWindow {
    /// Creates a new native Win32 layered popup window without stealing focus.
    pub fn new() -> Result<Self, PlatformError> {
        use windows::core::w;
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Gdi::CreateCompatibleDC;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, RegisterClassW, CS_HREDRAW, CS_VREDRAW, WNDCLASSW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };

        let class_name = w!("MaelstromDeckbookOverlayClass");

        // SAFETY: Standard Win32 `WNDPROC` forwarding all window messages to `DefWindowProcW`.
        unsafe extern "system" fn overlay_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        // SAFETY: Registers a static UTF-16 class literal and creates a non-activating `WS_EX_LAYERED`
        // popup window + memory DC owned by `Self` and torn down on `Drop`.
        unsafe {
            let hinstance = GetModuleHandleW(None)
                .map_err(|e| PlatformError::Generic(format!("GetModuleHandleW failed: {}", e)))?;

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(overlay_wndproc),
                hInstance: hinstance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };

            let _ = RegisterClassW(&wc);

            let ex_style = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
            let hwnd = CreateWindowExW(
                ex_style,
                class_name,
                w!("Maelstrom Deckbook Overlay"),
                WS_POPUP,
                0,
                0,
                100,
                100,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| PlatformError::Generic(format!("CreateWindowExW failed: {}", e)))?;

            let hdc_mem = CreateCompatibleDC(None);

            Ok(Self {
                hwnd: Some(hwnd),
                visible: false,
                bounds: PhysicalRect::default(),
                hdc_mem: if hdc_mem.0.is_null() {
                    None
                } else {
                    Some(hdc_mem)
                },
                hbitmap: None,
                old_hbitmap: None,
                allocated_size: (0, 0),
            })
        }
    }

    fn ensure_surface_size(&mut self, width: u32, height: u32) -> Result<(), PlatformError> {
        use windows::Win32::Graphics::Gdi::{
            CreateDIBSection, DeleteObject, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS,
        };

        if self.allocated_size == (width, height) && self.hbitmap.is_some() {
            return Ok(());
        }

        let hdc_mem = match self.hdc_mem {
            Some(dc) => dc,
            None => {
                return Err(PlatformError::Generic("Memory DC not available".into()));
            }
        };

        // SAFETY: Deselects/deletes any prior GDI DIB section before allocating a new 32-bpp top-down DIB
        // on `hdc_mem` with a valid stack `BITMAPINFO` header.
        unsafe {
            // Clean up previous bitmap if allocated
            if let Some(old_obj) = self.old_hbitmap.take() {
                let _ = SelectObject(hdc_mem, old_obj);
            }
            if let Some(hb) = self.hbitmap.take() {
                let _ = DeleteObject(hb.into());
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbitmap =
                CreateDIBSection(Some(hdc_mem), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
                    .map_err(|e| {
                        PlatformError::Generic(format!("CreateDIBSection failed: {}", e))
                    })?;

            let old_obj = SelectObject(hdc_mem, hbitmap.into());
            self.hbitmap = Some(hbitmap);
            self.old_hbitmap = Some(old_obj);
            self.allocated_size = (width, height);
        }

        Ok(())
    }

    /// Applies or clears DWM capture-cloaking (`WDA_EXCLUDEFROMCAPTURE = 0x11`) on the Tactical
    /// Glass layered window (`PROP-TACTICAL-GLASS-01`) so `Windows.Graphics.Capture` sees 100%
    /// raw game pixels directly beneath Maelstrom's HUD/reticle overlay without self-feedback.
    pub fn set_capture_cloak(&self, cloak_enabled: bool) -> Result<(), PlatformError> {
        let hwnd = self
            .hwnd
            .ok_or_else(|| PlatformError::Generic("Window handle not present".into()))?;
        apply_tactical_glass_capture_cloak(hwnd.0 as usize as u64, cloak_enabled)
    }
}

/// Win32 `WDA_EXCLUDEFROMCAPTURE` display affinity value (`0x0000_0011`, Windows 10 2004+),
/// instructing DWM to render the Tactical Glass window onto the physical monitor while omitting
/// it from `Windows.Graphics.Capture` and BitBlt desktop captures (`PROP-TACTICAL-GLASS-01`).
pub const WDA_EXCLUDEFROMCAPTURE_RAW: u32 = 0x0000_0011;

/// Win32 `HTTRANSPARENT` hit-test code (`-1`) passing cursor events straight through Tactical Glass.
pub const GLASS_HTTRANSPARENT: i32 = -1;

/// Win32 `HTCLIENT` hit-test code (`1`) intercepting cursor events on Tactical Glass widgets/laser.
pub const GLASS_HTCLIENT: i32 = 1;

/// Evaluates the Win32 `WM_NCHITTEST` return code (`HTTRANSPARENT = -1` vs `HTCLIENT = 1`) for the
/// 4-mode Tactical Glass membrane (`PROP-TACTICAL-GLASS-01`).
#[must_use]
pub const fn tactical_glass_nchittest_code(
    permeability: maelstrom_core::focus_mux::MembranePermeability,
    in_widget_bounds: bool,
    alt_shift_held: bool,
) -> i32 {
    if maelstrom_core::focus_mux::should_intercept_glass_point(
        permeability,
        in_widget_bounds,
        alt_shift_held,
    ) {
        GLASS_HTCLIENT
    } else {
        GLASS_HTTRANSPARENT
    }
}

/// Configures DWM `SetWindowDisplayAffinity` (`WDA_EXCLUDEFROMCAPTURE` when `cloak_enabled == true`,
/// `WDA_NONE` when `false`) on a top-level layered window owned by the current process.
pub fn apply_tactical_glass_capture_cloak(
    hwnd_raw: u64,
    cloak_enabled: bool,
) -> Result<(), PlatformError> {
    if hwnd_raw == 0 {
        return Err(PlatformError::Generic(
            "cannot apply capture cloak to null HWND".into(),
        ));
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY,
        };
        let affinity = if cloak_enabled {
            WINDOW_DISPLAY_AFFINITY(WDA_EXCLUDEFROMCAPTURE_RAW)
        } else {
            WINDOW_DISPLAY_AFFINITY(0)
        };
        let hwnd = HWND(hwnd_raw as usize as *mut core::ffi::c_void);
        // SAFETY: `SetWindowDisplayAffinity` validates `hwnd` and current-process ownership in
        // User32, returning a typed `windows::core::Result<()>` on invalid handles without UB.
        unsafe {
            SetWindowDisplayAffinity(hwnd, affinity).map_err(|e| {
                PlatformError::Generic(format!("SetWindowDisplayAffinity failed: {e}"))
            })?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = cloak_enabled;
        Ok(())
    }
}

#[cfg(windows)]
impl OverlayWindowBackend for Win32LayeredWindow {
    fn is_visible(&self) -> bool {
        self.visible
    }

    fn bounds(&self) -> PhysicalRect {
        self.bounds
    }

    fn show(&mut self, bounds: PhysicalRect) -> Result<(), PlatformError> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        };

        let hwnd = match self.hwnd {
            Some(h) => h,
            None => return Err(PlatformError::Generic("Window handle not present".into())),
        };

        self.bounds = bounds;
        self.visible = true;

        // SAFETY: `hwnd` is a live owned layered popup window; `SWP_NOACTIVATE` shows without stealing focus.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND(-1_isize as *mut core::ffi::c_void)), // HWND_TOPMOST
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        Ok(())
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };

        let hwnd = match self.hwnd {
            Some(h) => h,
            None => return Ok(()),
        };

        self.visible = false;

        // SAFETY: Hides the owned layered popup window via `SWP_HIDEWINDOW | SWP_NOACTIVATE`.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE,
            );
        }

        Ok(())
    }

    fn update_surface(
        &mut self,
        bounds: PhysicalRect,
        framebuffer: &OverlayFrameBuffer,
    ) -> Result<(), PlatformError> {
        use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
        use windows::Win32::Graphics::Gdi::{
            SetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        };
        use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, UpdateLayeredWindow, SWP_NOACTIVATE, SWP_SHOWWINDOW, ULW_ALPHA,
        };

        let hwnd = match self.hwnd {
            Some(h) => h,
            None => return Err(PlatformError::Generic("Window handle not present".into())),
        };

        let w = bounds.width.max(1);
        let h = bounds.height.max(1);
        self.ensure_surface_size(w, h)?;

        let hdc_mem = match self.hdc_mem {
            Some(dc) => dc,
            None => return Err(PlatformError::Generic("HDC not available".into())),
        };
        let hbitmap = match self.hbitmap {
            Some(hb) => hb,
            None => return Err(PlatformError::Generic("HBITMAP not available".into())),
        };

        // Copy framebuffer pixels into DIB section
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        // SAFETY: `ensure_surface_size(w, h)` allocated `hbitmap` matching `framebuffer` `(w, h)` BGRA8 dimensions;
        // `SetDIBits`, `UpdateLayeredWindow`, and `SetWindowPos` read stack-live structs without stealing focus.
        unsafe {
            let _ = SetDIBits(
                Some(hdc_mem),
                hbitmap,
                0,
                h,
                framebuffer.as_bgra().as_ptr() as *const _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            let pt_dst = POINT {
                x: bounds.x,
                y: bounds.y,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let size_dst = SIZE {
                cx: w as i32,
                cy: h as i32,
            };

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size_dst),
                Some(hdc_mem),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            let _ = SetWindowPos(
                hwnd,
                Some(HWND(-1_isize as *mut core::ffi::c_void)), // HWND_TOPMOST
                bounds.x,
                bounds.y,
                w as i32,
                h as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        self.visible = true;
        self.bounds = bounds;

        Ok(())
    }
}

#[cfg(windows)]
impl Drop for Win32LayeredWindow {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject};
        use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

        // SAFETY: Restores original `HGDIOBJ`, deletes owned `HDC`/`HBITMAP`, and destroys `hwnd` once on `Drop`.
        unsafe {
            if let Some(hdc) = self.hdc_mem.take() {
                if let Some(old_obj) = self.old_hbitmap.take() {
                    let _ = SelectObject(hdc, old_obj);
                }
                let _ = DeleteDC(hdc);
            }
            if let Some(hb) = self.hbitmap.take() {
                let _ = DeleteObject(hb.into());
            }
            if let Some(hwnd) = self.hwnd.take() {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

/// Unified manager coordinating state, rendering, and window surface presentation.
pub struct DeckbookOverlayManager {
    pub coordinator: DeckbookOverlayCoordinator,
    pub framebuffer: OverlayFrameBuffer,
    pub backend: Box<dyn OverlayWindowBackend>,
}

impl DeckbookOverlayManager {
    /// Creates a new overlay manager wrapping a coordinator and an `OverlayWindowBackend`.
    pub fn new(
        coordinator: DeckbookOverlayCoordinator,
        backend: Box<dyn OverlayWindowBackend>,
    ) -> Self {
        let initial_bounds = coordinator.client_rect;
        let w = initial_bounds.width.max(1);
        let h = initial_bounds.height.max(1);
        Self {
            coordinator,
            framebuffer: OverlayFrameBuffer::new(w, h),
            backend,
        }
    }

    /// Creates an overlay manager using the mock backend for deterministic testing.
    pub fn with_mock(coordinator: DeckbookOverlayCoordinator) -> Self {
        Self::new(coordinator, Box::new(MockOverlayWindow::new()))
    }

    /// Creates an overlay manager using the native Win32 layered window backend.
    #[cfg(windows)]
    pub fn new_native(coordinator: DeckbookOverlayCoordinator) -> Result<Self, PlatformError> {
        let win = Win32LayeredWindow::new()?;
        Ok(Self::new(coordinator, Box::new(win)))
    }

    pub fn coordinator(&self) -> &DeckbookOverlayCoordinator {
        &self.coordinator
    }

    pub fn coordinator_mut(&mut self) -> &mut DeckbookOverlayCoordinator {
        &mut self.coordinator
    }

    pub fn backend(&self) -> &dyn OverlayWindowBackend {
        &*self.backend
    }

    pub fn backend_mut(&mut self) -> &mut dyn OverlayWindowBackend {
        &mut *self.backend
    }

    pub fn framebuffer(&self) -> &OverlayFrameBuffer {
        &self.framebuffer
    }

    /// Evaluates visibility, rasterizes active overlay components, and presents to the backend window.
    pub fn sync_and_render(&mut self) -> Result<bool, PlatformError> {
        let should_show = self.coordinator.is_dock_visible || self.coordinator.is_book_expanded;

        if !should_show {
            if self.backend.is_visible() {
                self.backend.hide()?;
            }
            return Ok(false);
        }

        let surface_bounds = self.coordinator.client_rect;
        if surface_bounds.is_empty() {
            if self.backend.is_visible() {
                self.backend.hide()?;
            }
            return Ok(false);
        }

        // Resize framebuffer to match client area
        self.framebuffer
            .resize(surface_bounds.width, surface_bounds.height);

        // Rasterize overlay components
        SoftwareOverlayRenderer::render_overlay_frame(&self.coordinator, &mut self.framebuffer);

        // Present to the layered window backend
        self.backend
            .update_surface(surface_bounds, &self.framebuffer)?;

        Ok(true)
    }

    /// Handles a click at physical screen coordinates, dispatches the event, and refreshes the presentation.
    pub fn dispatch_click(
        &mut self,
        screen_x: i32,
        screen_y: i32,
    ) -> Result<DeckbookOverlayEvent, PlatformError> {
        let event = self.coordinator.handle_click(screen_x, screen_y);
        self.sync_and_render()?;
        Ok(event)
    }

    /// Executes a sequential ladder logic scan cycle across all folio cards in this overlay manager.
    pub fn scan_ladder_logic(
        &self,
        tags: &mut std::collections::BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> Vec<maelstrom_core::folio::RungEvaluationResult> {
        self.coordinator.scan_ladder_logic(tags, delta_time_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::folio::{CardSchool, SpellbookCard, SpellbookFolio, SpellbookTab};

    #[test]
    fn test_mock_overlay_window_lifecycle() {
        let mut mock = MockOverlayWindow::new();
        assert!(!mock.is_visible());

        let bounds = PhysicalRect::new(100, 100, 800, 600);
        mock.show(bounds).unwrap();
        assert!(mock.is_visible());
        assert_eq!(mock.bounds(), bounds);

        mock.hide().unwrap();
        assert!(!mock.is_visible());

        let fb = OverlayFrameBuffer::new(800, 600);
        mock.update_surface(bounds, &fb).unwrap();
        assert!(mock.is_visible());
        assert_eq!(mock.update_count, 1);
        assert_eq!(mock.last_frame_size, (800, 600));
        assert_eq!(mock.last_frame_bytes, 800 * 600 * 4);
    }

    #[test]
    fn test_manager_sync_and_render_flow() {
        let coord = DeckbookOverlayCoordinator::with_default_folio(0x1001);
        let mut manager = DeckbookOverlayManager::with_mock(coord);

        let client = PhysicalRect::new(0, 0, 1280, 720);

        // Initially not visible (un-ticked)
        let visible = manager.sync_and_render().unwrap();
        assert!(!visible);
        assert!(!manager.backend().is_visible());

        // Tick when target gains focus
        manager
            .coordinator_mut()
            .tick(true, false, 0x1001, client, 96);
        let visible2 = manager.sync_and_render().unwrap();
        assert!(visible2);
        assert!(manager.backend().is_visible());
        assert_eq!(manager.backend().bounds(), client);
        assert_eq!(manager.framebuffer().width, 1280);
        assert_eq!(manager.framebuffer().height, 720);

        // Click dock button to open book
        let dock = manager.coordinator().dock_bounds();
        let ev = manager.dispatch_click(dock.x + 5, dock.y + 5).unwrap();
        assert_eq!(
            ev,
            DeckbookOverlayEvent::ToggleBookRequested { expanded: true }
        );
        assert!(manager.coordinator().is_book_expanded);
        assert!(manager.backend().is_visible());

        // Target window loses focus -> should hide automatically
        manager
            .coordinator_mut()
            .tick(true, false, 0x9999, client, 96);
        let visible3 = manager.sync_and_render().unwrap();
        assert!(!visible3);
        assert!(!manager.backend().is_visible());
    }

    #[test]
    fn test_manager_click_interactions_and_flips() {
        let card = SpellbookCard::new("c1", "Firecat", 1, 95, CardSchool::Fire);
        let folio = SpellbookFolio::new(vec![card]);
        let coord = DeckbookOverlayCoordinator::new(0x2002, folio);
        let mut manager = DeckbookOverlayManager::with_mock(coord);

        let client = PhysicalRect::new(0, 0, 1920, 1080);
        manager
            .coordinator_mut()
            .tick(true, false, 0x2002, client, 96);
        manager.coordinator_mut().expand_book();
        manager.sync_and_render().unwrap();

        let book = manager.coordinator().book_bounds();

        // Click Sensory tab
        let tab_bounds = manager
            .coordinator()
            .folio
            .layout
            .tab_bounds(SpellbookTab::Sensory);
        let (tab_x, tab_y) = crate::deckbook_overlay::normalized_to_screen(
            maelstrom_core::viewport_grid::NormalizedPoint::new_clamped(
                (tab_bounds.u_min + tab_bounds.u_max) * 0.5,
                (tab_bounds.v_min + tab_bounds.v_max) * 0.5,
            ),
            book,
        );
        let ev = manager.dispatch_click(tab_x, tab_y).unwrap();
        assert_eq!(ev, DeckbookOverlayEvent::TabSwitched(SpellbookTab::Sensory));
        assert_eq!(
            manager.coordinator().folio.active_tab,
            SpellbookTab::Sensory
        );

        // Click close button
        let close_bounds = manager.coordinator().folio.layout.close_button_bounds();
        let (close_x, close_y) = crate::deckbook_overlay::normalized_to_screen(
            maelstrom_core::viewport_grid::NormalizedPoint::new_clamped(
                (close_bounds.u_min + close_bounds.u_max) * 0.5,
                (close_bounds.v_min + close_bounds.v_max) * 0.5,
            ),
            book,
        );
        let close_ev = manager.dispatch_click(close_x, close_y).unwrap();
        assert_eq!(close_ev, DeckbookOverlayEvent::CloseRequested);
        assert!(!manager.coordinator().is_book_expanded);
    }

    #[test]
    fn tactical_glass_hit_test_and_null_cloak_fail_closed() {
        use maelstrom_core::focus_mux::MembranePermeability;
        assert_eq!(
            tactical_glass_nchittest_code(MembranePermeability::PassThroughAr, true, true),
            GLASS_HTTRANSPARENT
        );
        assert_eq!(
            tactical_glass_nchittest_code(MembranePermeability::SemiPermeableWidgets, true, false),
            GLASS_HTCLIENT
        );
        assert_eq!(
            tactical_glass_nchittest_code(MembranePermeability::SemiPermeableWidgets, false, false),
            GLASS_HTTRANSPARENT
        );
        assert_eq!(
            tactical_glass_nchittest_code(MembranePermeability::TelestratorLaser, false, true),
            GLASS_HTCLIENT
        );
        assert_eq!(
            tactical_glass_nchittest_code(MembranePermeability::FullGlassIntercept, false, false),
            GLASS_HTCLIENT
        );
        assert!(apply_tactical_glass_capture_cloak(0, true).is_err());
    }
}
