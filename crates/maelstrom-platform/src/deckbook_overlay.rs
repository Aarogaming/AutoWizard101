//! `deckbook_overlay`: Native Wizard101-styled Secondary Deckbook Overlay & HUD Anchor.
//!
//! # Architecture & Non-Invasive Safety (`W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Non-Invasive External HUD:
//!    - Anchors non-invasively to the Wizard101 window client rect without memory injection,
//!      binary patching, or DLL hooks.
//!    - Operates as an external `WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST` floating window.
//! 2. Precise Physical <-> Normalized Geometry:
//!    - Anchors the bottom-right Grimoire Dock button and centered two-page Spellbook Folio.
//!    - Accounts for high-DPI scaling (96..=384 DPI) and window resizing.
//!    - Bi-directional projection between physical screen pixels and normalized [0.0, 1.0] coordinates.
//! 3. Interactive State Machine:
//!    - Manages dock icon visibility, book expansion, card selection, settings gear flips,
//!      category tabs (`Deck`, `Routines`, `Sensory`, `Locomotion`, `Supervisor`), and pagination.
//! 4. Focus-Coupled Visibility Policy:
//!    - Seamlessly displays only when the target Wizard101 window is running, non-minimized,
//!      and holds foreground focus. Automatically parks/hides when focus shifts.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.overlay.coordinate",
        inputs: &["window-bounds", "visibility-policy"],
        outputs: &["dock-and-book-bounds"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::folio::{
    CardFace, CardSchool, PageSide, RungEvaluationResult, SpellbookCard, SpellbookFolio,
    SpellbookHitTarget, SpellbookTab,
};
use maelstrom_core::viewport_grid::NormalizedPoint;

/// Win32 window extended style flags required for non-invasive, focus-preserving HUD overlay.
pub mod win32_overlay_flags {
    /// Window style: Layered window for transparency / alpha compositing.
    pub const WS_EX_LAYERED: u32 = 0x00080000;
    /// Window style: Transparent to mouse clicks when pass-through is active.
    pub const WS_EX_TRANSPARENT: u32 = 0x00000020;
    /// Window style: Do not activate or steal foreground focus when clicked.
    pub const WS_EX_NOACTIVATE: u32 = 0x08000000;
    /// Window style: Topmost Z-order relative to the desktop.
    pub const WS_EX_TOPMOST: u32 = 0x00000008;
    /// SetWindowPos flag: Do not activate the window.
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    /// SetWindowPos flag: Displays the window.
    pub const SWP_SHOWWINDOW: u32 = 0x0040;
    /// SetWindowPos flag: Hides the window.
    pub const SWP_HIDEWINDOW: u32 = 0x0080;

    /// Standard combination of extended styles for the interactive Maelstrom HUD overlay.
    pub fn standard_overlay_ex_style() -> u32 {
        WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST
    }
}

/// Physical rectangle in screen pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn right(&self) -> i32 {
        self.x + self.width as i32
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height as i32
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
}

/// Computes the DPI scale factor clamped to the supported range (96..=384 DPI).
pub fn dpi_scale_factor(dpi: u32) -> f64 {
    let clamped_dpi = dpi.clamp(96, 384);
    clamped_dpi as f64 / 96.0
}

/// Computes the physical screen bounds of the bottom-right Grimoire Dock button.
pub fn calculate_dock_bounds(client: PhysicalRect, dpi: u32) -> PhysicalRect {
    if client.is_empty() {
        return PhysicalRect::default();
    }
    let scale = dpi_scale_factor(dpi);
    let size = (52.0 * scale).ceil() as u32;
    let margin = (16.0 * scale).ceil() as i32;
    let bottom_offset = (32.0 * scale) as i32;

    let required_w = size as i32 + margin;
    let required_h = size as i32 + margin + bottom_offset;

    if (client.width as i32) < required_w || (client.height as i32) < required_h {
        return PhysicalRect::default();
    }

    PhysicalRect::new(
        client.right() - size as i32 - margin,
        client.bottom() - size as i32 - margin - bottom_offset,
        size,
        size,
    )
}

/// Computes the physical screen bounds of the centered two-page Spellbook Folio overlay.
pub fn calculate_book_bounds(client: PhysicalRect, dpi: u32) -> PhysicalRect {
    if client.is_empty() {
        return PhysicalRect::default();
    }
    let scale = dpi_scale_factor(dpi);
    let max_w = (940.0 * scale).ceil() as u32;
    let max_h = (600.0 * scale).ceil() as u32;
    let margin_pad = (32.0 * scale) as u32;

    let width = client.width.saturating_sub(margin_pad).min(max_w);
    let height = client.height.saturating_sub(margin_pad).min(max_h);

    if width == 0 || height == 0 {
        return PhysicalRect::default();
    }

    let x = client.x + (client.width as i32 - width as i32) / 2;
    let y = client.y + (client.height as i32 - height as i32) / 2;

    PhysicalRect::new(x, y, width, height)
}

/// Maps a global screen coordinate `(screen_x, screen_y)` inside `bounds` to a `NormalizedPoint`.
pub fn screen_to_normalized(
    screen_x: i32,
    screen_y: i32,
    bounds: PhysicalRect,
) -> Option<NormalizedPoint> {
    if !bounds.contains(screen_x, screen_y) || bounds.is_empty() {
        return None;
    }
    let rel_x = (screen_x - bounds.x) as f32;
    let rel_y = (screen_y - bounds.y) as f32;
    let u = rel_x / bounds.width as f32;
    let v = rel_y / bounds.height as f32;
    Some(NormalizedPoint::new_clamped(u, v))
}

/// Maps a `NormalizedPoint` inside `bounds` back to physical global screen coordinates.
pub fn normalized_to_screen(point: NormalizedPoint, bounds: PhysicalRect) -> (i32, i32) {
    let screen_x = bounds.x + (point.u * bounds.width as f32).round() as i32;
    let screen_y = bounds.y + (point.v * bounds.height as f32).round() as i32;
    (screen_x, screen_y)
}

/// Policy governing whether the Maelstrom secondary overlay should be rendered.
pub struct DeckbookVisibilityPolicy;

impl DeckbookVisibilityPolicy {
    /// Determines whether the overlay should be shown based on target window focus and state.
    pub fn should_show(
        target_is_current: bool,
        is_minimized: bool,
        target_hwnd: u64,
        foreground_hwnd: u64,
    ) -> bool {
        target_is_current && !is_minimized && target_hwnd != 0 && target_hwnd == foreground_hwnd
    }
}

/// High-level event resulting from user interaction with the secondary Deckbook overlay.
#[derive(Debug, Clone, PartialEq)]
pub enum DeckbookOverlayEvent {
    /// Dock button clicked: toggled folio expanded state.
    ToggleBookRequested { expanded: bool },
    /// Card body clicked in folio: card selected.
    CardSelected {
        card_id: String,
        page_side: PageSide,
        slot_index: usize,
    },
    /// Settings gear button clicked on a card: toggled front/back face.
    CardFlipped { card_id: String, new_face: CardFace },
    /// Category navigation tab switched.
    TabSwitched(SpellbookTab),
    /// Previous spread page navigation clicked.
    PrevPage,
    /// Next spread page navigation clicked.
    NextPage,
    /// Close 'X' button clicked: collapses folio.
    CloseRequested,
    /// Spiral seal icon clicked.
    SpiralSealClicked,
    /// Background clicked within book bounds.
    BackgroundClicked,
    /// Clicked outside overlay bounds.
    OutsideClicked,
}

/// Interactive coordinator managing the secondary Deckbook overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct DeckbookOverlayCoordinator {
    pub target_hwnd: u64,
    pub is_dock_visible: bool,
    pub is_book_expanded: bool,
    pub client_rect: PhysicalRect,
    pub dpi: u32,
    pub folio: SpellbookFolio,
    pub selected_card_id: Option<String>,
}

impl DeckbookOverlayCoordinator {
    /// Creates a new overlay coordinator with the specified target HWND and folio.
    pub fn new(target_hwnd: u64, folio: SpellbookFolio) -> Self {
        Self {
            target_hwnd,
            is_dock_visible: false,
            is_book_expanded: false,
            client_rect: PhysicalRect::default(),
            dpi: 96,
            folio,
            selected_card_id: None,
        }
    }

    /// Creates a coordinator populated with standard starter cards.
    pub fn with_default_folio(target_hwnd: u64) -> Self {
        let cards = vec![
            SpellbookCard::new("card_1", "Meteor Strike", 4, 85, CardSchool::Fire),
            SpellbookCard::new("card_2", "Tower Shield", 0, 100, CardSchool::Ice),
            SpellbookCard::new("card_3", "Tempest Storm", 6, 80, CardSchool::Storm),
            SpellbookCard::new("card_4", "Satyr Heal", 4, 90, CardSchool::Life),
        ];
        Self::new(target_hwnd, SpellbookFolio::new(cards))
    }

    /// Current physical screen bounds of the dock button.
    pub fn dock_bounds(&self) -> PhysicalRect {
        calculate_dock_bounds(self.client_rect, self.dpi)
    }

    /// Current physical screen bounds of the expanded two-page spellbook folio.
    pub fn book_bounds(&self) -> PhysicalRect {
        calculate_book_bounds(self.client_rect, self.dpi)
    }

    /// Toggles the expanded visibility of the two-page spellbook folio.
    pub fn toggle_book(&mut self) -> bool {
        self.is_book_expanded = !self.is_book_expanded;
        self.is_book_expanded
    }

    /// Explicitly expands the spellbook folio.
    pub fn expand_book(&mut self) {
        self.is_book_expanded = true;
    }

    /// Explicitly collapses the spellbook folio.
    pub fn collapse_book(&mut self) {
        self.is_book_expanded = false;
    }

    /// Updates window metrics and visibility policy on a periodic tick.
    pub fn tick(
        &mut self,
        target_is_current: bool,
        is_minimized: bool,
        foreground_hwnd: u64,
        client_rect: PhysicalRect,
        dpi: u32,
    ) -> bool {
        self.client_rect = client_rect;
        self.dpi = dpi;

        let should_show = DeckbookVisibilityPolicy::should_show(
            target_is_current,
            is_minimized,
            self.target_hwnd,
            foreground_hwnd,
        );

        self.is_dock_visible = should_show && !self.dock_bounds().is_empty();

        if !should_show {
            self.is_book_expanded = false;
        }

        should_show
    }

    /// Handles a user mouse click at physical screen coordinates `(screen_x, screen_y)`.
    pub fn handle_click(&mut self, screen_x: i32, screen_y: i32) -> DeckbookOverlayEvent {
        // 1. Check Grimoire dock button click first (dock button always toggles)
        if self.is_dock_visible {
            let dock_rect = self.dock_bounds();
            if dock_rect.contains(screen_x, screen_y) {
                let expanded = self.toggle_book();
                return DeckbookOverlayEvent::ToggleBookRequested { expanded };
            }
        }

        // 2. If book is expanded, process folio interactions
        if self.is_book_expanded {
            let book_rect = self.book_bounds();
            if book_rect.contains(screen_x, screen_y) {
                if let Some(norm_pt) = screen_to_normalized(screen_x, screen_y, book_rect) {
                    let left_cards = self.folio.left_page_cards().to_vec();
                    let right_cards = self.folio.right_page_cards().to_vec();

                    let hit = self
                        .folio
                        .layout
                        .hit_test(norm_pt, &left_cards, &right_cards);
                    return match hit {
                        SpellbookHitTarget::CardBody {
                            card_id,
                            page_side,
                            slot_index,
                        } => {
                            self.selected_card_id = Some(card_id.clone());
                            DeckbookOverlayEvent::CardSelected {
                                card_id,
                                page_side,
                                slot_index,
                            }
                        }
                        SpellbookHitTarget::SettingsGear { card_id } => {
                            // Find card and flip
                            let new_face = if let Some(c) =
                                self.folio.cards.iter_mut().find(|c| c.id == card_id)
                            {
                                c.flip();
                                c.face
                            } else {
                                CardFace::Front
                            };
                            DeckbookOverlayEvent::CardFlipped { card_id, new_face }
                        }
                        SpellbookHitTarget::Tab(tab) => {
                            self.folio.active_tab = tab;
                            DeckbookOverlayEvent::TabSwitched(tab)
                        }
                        SpellbookHitTarget::PrevPage => {
                            if self.folio.current_spread_index > 0 {
                                self.folio.current_spread_index -= 1;
                            }
                            DeckbookOverlayEvent::PrevPage
                        }
                        SpellbookHitTarget::NextPage => {
                            if self.folio.current_spread_index + 1 < self.folio.total_spreads() {
                                self.folio.current_spread_index += 1;
                            }
                            DeckbookOverlayEvent::NextPage
                        }
                        SpellbookHitTarget::CloseButton => {
                            self.collapse_book();
                            DeckbookOverlayEvent::CloseRequested
                        }
                        SpellbookHitTarget::SpiralSeal => DeckbookOverlayEvent::SpiralSealClicked,
                        SpellbookHitTarget::FolioBackground => {
                            DeckbookOverlayEvent::BackgroundClicked
                        }
                        SpellbookHitTarget::Outside => DeckbookOverlayEvent::BackgroundClicked,
                    };
                }
            } else {
                // Clicked outside both dock and book while expanded: collapse book
                self.collapse_book();
                return DeckbookOverlayEvent::OutsideClicked;
            }
        }

        DeckbookOverlayEvent::OutsideClicked
    }

    /// Executes a sequential ladder logic scan cycle across all folio cards.
    pub fn scan_ladder_logic(
        &self,
        tags: &mut std::collections::BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> Vec<RungEvaluationResult> {
        self.folio.scan_ladder_logic(tags, delta_time_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dpi_scale_factor_clamping() {
        assert_eq!(dpi_scale_factor(96), 1.0);
        assert_eq!(dpi_scale_factor(144), 1.5);
        assert_eq!(dpi_scale_factor(192), 2.0);
        assert_eq!(dpi_scale_factor(48), 1.0); // clamped to 96
        assert_eq!(dpi_scale_factor(500), 4.0); // clamped to 384
    }

    #[test]
    fn test_dock_bounds_docking_bottom_right() {
        let client = PhysicalRect::new(100, 100, 1280, 720);
        let dock = calculate_dock_bounds(client, 96);

        assert_eq!(dock.width, 52);
        assert_eq!(dock.height, 52);
        assert_eq!(dock.x, client.right() - 52 - 16);
        assert_eq!(dock.y, client.bottom() - 52 - 16 - 32);

        // Empty client produces empty dock
        let empty_client = PhysicalRect::default();
        assert!(calculate_dock_bounds(empty_client, 96).is_empty());
    }

    #[test]
    fn test_book_bounds_centering() {
        let client = PhysicalRect::new(0, 0, 1920, 1080);
        let book = calculate_book_bounds(client, 96);

        assert_eq!(book.width, 940);
        assert_eq!(book.height, 600);
        assert_eq!(book.x, (1920 - 940) / 2);
        assert_eq!(book.y, (1080 - 600) / 2);

        // Constrained client sizes down cleanly
        let small_client = PhysicalRect::new(0, 0, 800, 500);
        let small_book = calculate_book_bounds(small_client, 96);
        assert_eq!(small_book.width, 800 - 32);
        assert_eq!(small_book.height, 500 - 32);
    }

    #[test]
    fn test_visibility_policy_requires_foreground_focus() {
        let target = 0x1234;
        assert!(DeckbookVisibilityPolicy::should_show(
            true, false, target, target
        ));
        assert!(!DeckbookVisibilityPolicy::should_show(
            false, false, target, target
        ));
        assert!(!DeckbookVisibilityPolicy::should_show(
            true, true, target, target
        ));
        assert!(!DeckbookVisibilityPolicy::should_show(
            true, false, target, 0x9999
        ));
        assert!(!DeckbookVisibilityPolicy::should_show(true, false, 0, 0));
    }

    #[test]
    fn test_screen_to_normalized_roundtrip() {
        let bounds = PhysicalRect::new(200, 100, 800, 600);
        let norm = screen_to_normalized(600, 400, bounds).unwrap();
        assert!((norm.u - 0.5).abs() < 1e-4);
        assert!((norm.v - 0.5).abs() < 1e-4);

        let (screen_x, screen_y) = normalized_to_screen(norm, bounds);
        assert_eq!(screen_x, 600);
        assert_eq!(screen_y, 400);

        assert_eq!(screen_to_normalized(100, 50, bounds), None);
    }

    #[test]
    fn test_coordinator_dock_click_toggles_book() {
        let mut coord = DeckbookOverlayCoordinator::with_default_folio(0x1000);
        let client = PhysicalRect::new(0, 0, 1280, 720);

        // Tick to active
        let visible = coord.tick(true, false, 0x1000, client, 96);
        assert!(visible);
        assert!(coord.is_dock_visible);
        assert!(!coord.is_book_expanded);

        // Click dock button
        let dock = coord.dock_bounds();
        let ev = coord.handle_click(dock.x + 5, dock.y + 5);
        assert_eq!(
            ev,
            DeckbookOverlayEvent::ToggleBookRequested { expanded: true }
        );
        assert!(coord.is_book_expanded);

        // Click dock button again collapses
        let ev2 = coord.handle_click(dock.x + 5, dock.y + 5);
        assert_eq!(
            ev2,
            DeckbookOverlayEvent::ToggleBookRequested { expanded: false }
        );
        assert!(!coord.is_book_expanded);
    }

    #[test]
    fn test_coordinator_book_interaction_and_gear_flip() {
        let mut coord = DeckbookOverlayCoordinator::with_default_folio(0x1000);
        let client = PhysicalRect::new(0, 0, 1280, 720);
        coord.tick(true, false, 0x1000, client, 96);
        coord.expand_book();

        let book = coord.book_bounds();

        // 1. Click Tab 'Sensory'
        let tab_norm = coord.folio.layout.tab_bounds(SpellbookTab::Sensory);
        let (tab_x, tab_y) = normalized_to_screen(
            NormalizedPoint::new_clamped(
                (tab_norm.u_min + tab_norm.u_max) * 0.5,
                (tab_norm.v_min + tab_norm.v_max) * 0.5,
            ),
            book,
        );
        let tab_ev = coord.handle_click(tab_x, tab_y);
        assert_eq!(
            tab_ev,
            DeckbookOverlayEvent::TabSwitched(SpellbookTab::Sensory)
        );
        assert_eq!(coord.folio.active_tab, SpellbookTab::Sensory);

        // 2. Click Close 'X' button
        let close_norm = coord.folio.layout.close_button_bounds();
        let (close_x, close_y) = normalized_to_screen(
            NormalizedPoint::new_clamped(
                (close_norm.u_min + close_norm.u_max) * 0.5,
                (close_norm.v_min + close_norm.v_max) * 0.5,
            ),
            book,
        );
        let close_ev = coord.handle_click(close_x, close_y);
        assert_eq!(close_ev, DeckbookOverlayEvent::CloseRequested);
        assert!(!coord.is_book_expanded);
    }

    #[test]
    fn test_coordinator_focus_loss_hides_book() {
        let mut coord = DeckbookOverlayCoordinator::with_default_folio(0x1000);
        let client = PhysicalRect::new(0, 0, 1280, 720);
        coord.tick(true, false, 0x1000, client, 96);
        coord.expand_book();
        assert!(coord.is_book_expanded);

        // Focus shifts to another window
        let visible = coord.tick(true, false, 0x9999, client, 96);
        assert!(!visible);
        assert!(!coord.is_dock_visible);
        assert!(!coord.is_book_expanded);
    }
}
