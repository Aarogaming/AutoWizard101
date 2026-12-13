//! `overlay_renderer`: Software pixel-buffer rasterizer for W101 Secondary Deckbook Overlay.
//!
//! # Architecture & Capabilities
//! 1. Zero-Dependency 32-bit Framebuffer:
//!    - Renders into a 32-bit BGRA (`[B, G, R, A]`) pixel buffer suitable for direct Win32
//!      `UpdateLayeredWindow`, Direct2D `CreateBitmap`, or headless testing.
//!    - Implements Porter-Duff source-over alpha blending for smooth anti-aliased edges,
//!      aged parchment tones, gold filigree highlights, and translucent blueprint overlays.
//! 2. Pixel-Accurate W101 Deckbook Elements:
//!    - Grimoire Dock Button: circular leather token with gold border and vortex symbol.
//!    - W101 Spell Card (Front): aged parchment fill, school border stroke, pip cost orb,
//!      accuracy badge, title banner ribbon, artwork frame, description text box, and settings gear.
//!    - Studio 5000 Ladder Logic Card (Back): navy blueprint fill, energized L1 and return L2 power rails,
//!      rung signal wires, contacts, coils, and flip button.
//!    - Folio Two-Page Spread: leather cover binding, center spine shadow, category navigation tabs
//!      (`Deck`, `Routines`, `Sensory`, `Locomotion`, `Supervisor`), pagination footer, and close button.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.overlay.rasterize",
        inputs: &["overlay-state"],
        outputs: &["pixel-buffer"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::folio::{CardFace, CardSchool, SpellbookCard, SpellbookFolio, SpellbookTab};

use crate::deckbook_overlay::{DeckbookOverlayCoordinator, PhysicalRect};

/// Canonical BGRA 32-bit color constants for the overlay theme.
pub mod color_bgra {
    pub const TRANSPARENT: [u8; 4] = [0, 0, 0, 0];
    pub const BLACK: [u8; 4] = [0, 0, 0, 255];
    pub const WHITE: [u8; 4] = [255, 255, 255, 255];

    // Leather Book Cover
    pub const LEATHER_COVER: [u8; 4] = [25, 34, 59, 255]; // #3B2219
    pub const LEATHER_DARK: [u8; 4] = [14, 20, 35, 255]; // #23140E
    pub const LEATHER_SPINE: [u8; 4] = [37, 51, 86, 255]; // #563325

    // Gold Trim & Filigree
    pub const GOLD_FILIGREE: [u8; 4] = [55, 175, 212, 255]; // #D4AF37
    pub const GOLD_BRIGHT: [u8; 4] = [15, 196, 241, 255]; // #F1C40F
    pub const GOLD_HOVER: [u8; 4] = [100, 215, 255, 255];

    // Parchment Pages
    pub const PARCHMENT_FILL: [u8; 4] = [216, 238, 246, 255]; // #F6EED8
    pub const PARCHMENT_BORDER: [u8; 4] = [140, 182, 200, 255]; // #C8B68C
    pub const PARCHMENT_TEXT_BOX: [u8; 4] = [235, 251, 255, 255]; // #FFFBEE
    pub const PARCHMENT_INK: [u8; 4] = [44, 30, 25, 255];

    // Studio 5000 Blueprint Schematics
    pub const BLUEPRINT_BG: [u8; 4] = [46, 30, 16, 245]; // #101E2E with alpha
    pub const BLUEPRINT_BORDER: [u8; 4] = [219, 152, 52, 255]; // #3498DB
    pub const POWER_RAIL_L1: [u8; 4] = [113, 204, 46, 255]; // #2ECC71
    pub const RETURN_RAIL_L2: [u8; 4] = [166, 165, 149, 255]; // #95A5A6
    pub const RUNG_WIRE: [u8; 4] = [219, 152, 52, 255]; // #3498DB
    pub const CYAN_GLOW: [u8; 4] = [211, 210, 0, 255]; // #00D2D3
}

/// Converts a hex color string (e.g., `#D63312` or `52B2CF`) to `[B, G, R, A]`.
pub fn hex_to_bgra(hex: &str, alpha: u8) -> [u8; 4] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return [b, g, r, alpha];
        }
    }
    [255, 255, 255, alpha]
}

/// Maps a `CardSchool` into its canonical 32-bit BGRA color.
pub fn school_to_bgra(school: &CardSchool) -> [u8; 4] {
    hex_to_bgra(school.color_hex(), 255)
}

/// 32-bit BGRA software frame buffer for transparent overlay compositing.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayFrameBuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl OverlayFrameBuffer {
    /// Constructs a new framebuffer initialized to fully transparent black.
    pub fn new(width: u32, height: u32) -> Self {
        let size = (width as usize) * (height as usize) * 4;
        Self {
            width,
            height,
            pixels: vec![0u8; size],
        }
    }

    /// Resizes the buffer if dimensions differ, preserving capacity where possible.
    pub fn resize(&mut self, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let size = (width as usize) * (height as usize) * 4;
        self.pixels.resize(size, 0);
    }

    /// Clears the entire buffer to the specified BGRA color.
    pub fn clear(&mut self, color: [u8; 4]) {
        for chunk in self.pixels.chunks_exact_mut(4) {
            chunk.copy_from_slice(&color);
        }
    }

    /// Plots a single pixel with Porter-Duff source-over alpha blending.
    pub fn set_pixel(&mut self, x: i32, y: i32, src: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let src_a = src[3] as u32;
        if src_a == 0 {
            return;
        }

        let offset = ((y as usize * self.width as usize) + x as usize) * 4;
        if src_a == 255 {
            self.pixels[offset..offset + 4].copy_from_slice(&src);
            return;
        }

        let inv_a = 255 - src_a;
        let dst_b = self.pixels[offset] as u32;
        let dst_g = self.pixels[offset + 1] as u32;
        let dst_r = self.pixels[offset + 2] as u32;
        let dst_a = self.pixels[offset + 3] as u32;

        let out_b = (src[0] as u32 * src_a + dst_b * inv_a) / 255;
        let out_g = (src[1] as u32 * src_a + dst_g * inv_a) / 255;
        let out_r = (src[2] as u32 * src_a + dst_r * inv_a) / 255;
        let out_a = src_a + (dst_a * inv_a) / 255;

        self.pixels[offset] = out_b as u8;
        self.pixels[offset + 1] = out_g as u8;
        self.pixels[offset + 2] = out_r as u8;
        self.pixels[offset + 3] = out_a.min(255) as u8;
    }

    /// Fills a solid rectangle with alpha blending.
    pub fn fill_rect(&mut self, rect: PhysicalRect, color: [u8; 4]) {
        let x_min = rect.x.max(0);
        let y_min = rect.y.max(0);
        let x_max = rect.right().min(self.width as i32);
        let y_max = rect.bottom().min(self.height as i32);

        if x_min >= x_max || y_min >= y_max {
            return;
        }

        for y in y_min..y_max {
            for x in x_min..x_max {
                self.set_pixel(x, y, color);
            }
        }
    }

    /// Strokes a rectangle with the specified outline width.
    pub fn stroke_rect(&mut self, rect: PhysicalRect, stroke_w: u32, color: [u8; 4]) {
        if stroke_w == 0 || rect.is_empty() {
            return;
        }
        let sw = stroke_w as i32;

        // Top edge
        self.fill_rect(
            PhysicalRect::new(rect.x, rect.y, rect.width, stroke_w),
            color,
        );
        // Bottom edge
        self.fill_rect(
            PhysicalRect::new(rect.x, rect.bottom() - sw, rect.width, stroke_w),
            color,
        );
        // Left edge
        self.fill_rect(
            PhysicalRect::new(rect.x, rect.y, stroke_w, rect.height),
            color,
        );
        // Right edge
        self.fill_rect(
            PhysicalRect::new(rect.right() - sw, rect.y, stroke_w, rect.height),
            color,
        );
    }

    /// Fills a solid circle using midpoint circle rasterization.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, color: [u8; 4]) {
        if radius <= 0 {
            return;
        }
        let r2 = radius * radius;
        for dy in -radius..=radius {
            let y = cy + dy;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            let dx_max = ((r2 - dy * dy) as f64).sqrt().round() as i32;
            for dx in -dx_max..=dx_max {
                let x = cx + dx;
                self.set_pixel(x, y, color);
            }
        }
    }

    /// Strokes a circle outline using midpoint circle geometry.
    pub fn stroke_circle(&mut self, cx: i32, cy: i32, radius: i32, stroke_w: u32, color: [u8; 4]) {
        if radius <= 0 || stroke_w == 0 {
            return;
        }
        let r_outer = radius;
        let r_inner = (radius - stroke_w as i32).max(0);
        let r2_outer = r_outer * r_outer;
        let r2_inner = r_inner * r_inner;

        for dy in -radius..=radius {
            let y = cy + dy;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            for dx in -radius..=radius {
                let dist2 = dx * dx + dy * dy;
                if dist2 <= r2_outer && dist2 >= r2_inner {
                    self.set_pixel(cx + dx, y, color);
                }
            }
        }
    }

    /// Draws a line segment using Bresenham's line algorithm with thickness.
    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, stroke_w: u32, color: [u8; 4]) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        let mut cur_x = x0;
        let mut cur_y = y0;
        let half_w = (stroke_w as i32) / 2;

        loop {
            if stroke_w <= 1 {
                self.set_pixel(cur_x, cur_y, color);
            } else {
                for ox in -half_w..=half_w {
                    for oy in -half_w..=half_w {
                        self.set_pixel(cur_x + ox, cur_y + oy, color);
                    }
                }
            }

            if cur_x == x1 && cur_y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                cur_x += sx;
            }
            if e2 <= dx {
                err += dx;
                cur_y += sy;
            }
        }
    }

    /// Read-only access to raw 32-bit BGRA bytes.
    pub fn as_bgra(&self) -> &[u8] {
        &self.pixels
    }
}

/// Software rasterizer for Wizard101 Deckbook and Studio 5000 controller overlay.
pub struct SoftwareOverlayRenderer;

impl SoftwareOverlayRenderer {
    /// Renders the circular Grimoire dock button pinned at the bottom-right of the screen.
    pub fn render_dock_button(
        buffer: &mut OverlayFrameBuffer,
        bounds: PhysicalRect,
        hovered: bool,
    ) {
        if bounds.is_empty() {
            return;
        }
        let cx = bounds.x + (bounds.width as i32) / 2;
        let cy = bounds.y + (bounds.height as i32) / 2;
        let radius = ((bounds.width.min(bounds.height) as i32) / 2) - 2;

        if radius <= 4 {
            return;
        }

        // 1. Leather brown circular token
        buffer.fill_circle(cx, cy, radius, color_bgra::LEATHER_COVER);

        // 2. Gold filigree outer stroke
        let gold_color = if hovered {
            color_bgra::GOLD_BRIGHT
        } else {
            color_bgra::GOLD_FILIGREE
        };
        let stroke_w = if hovered { 3 } else { 2 };
        buffer.stroke_circle(cx, cy, radius, stroke_w, gold_color);

        // 3. Inner decorative ring
        let inner_r = radius - 4;
        if inner_r > 4 {
            buffer.stroke_circle(cx, cy, inner_r, 1, color_bgra::LEATHER_DARK);
        }

        // 4. Center Maelstrom spiral icon (concentric stylized vortex)
        let spiral_r = (radius / 2).max(2);
        buffer.stroke_circle(cx, cy, spiral_r, 2, gold_color);
        buffer.fill_circle(cx, cy, (spiral_r / 2).max(1), gold_color);
    }

    /// Renders a single `SpellbookCard` into the specified physical rect.
    pub fn render_card(
        buffer: &mut OverlayFrameBuffer,
        card: &SpellbookCard,
        rect: PhysicalRect,
        is_selected: bool,
    ) {
        if rect.width < 20 || rect.height < 20 {
            return;
        }

        match card.face {
            CardFace::Front => Self::render_card_front(buffer, card, rect, is_selected),
            CardFace::Back => Self::render_card_back(buffer, card, rect, is_selected),
        }
    }

    /// Renders the Front face of a W101 spell card.
    pub fn render_card_front(
        buffer: &mut OverlayFrameBuffer,
        card: &SpellbookCard,
        rect: PhysicalRect,
        is_selected: bool,
    ) {
        let school_color = school_to_bgra(&card.school);

        // 1. Parchment card body
        buffer.fill_rect(rect, color_bgra::PARCHMENT_FILL);

        // 2. School-colored border frame
        let border_stroke = if is_selected { 3 } else { 2 };
        let border_color = if is_selected {
            color_bgra::GOLD_FILIGREE
        } else {
            school_color
        };
        buffer.stroke_rect(rect, border_stroke, border_color);

        // 3. Pip cost orb (top-left circle)
        let pip_cx = rect.x + 16;
        let pip_cy = rect.y + 16;
        buffer.fill_circle(pip_cx, pip_cy, 11, color_bgra::BLACK);
        buffer.stroke_circle(pip_cx, pip_cy, 11, 2, color_bgra::GOLD_FILIGREE);
        buffer.fill_circle(pip_cx, pip_cy, 4, color_bgra::GOLD_BRIGHT);

        // 4. Settings gear button (top-right rect)
        let gear_size = 18;
        let gear_rect = PhysicalRect::new(
            rect.right() - gear_size - 4,
            rect.y + 4,
            gear_size as u32,
            gear_size as u32,
        );
        buffer.fill_rect(gear_rect, color_bgra::LEATHER_COVER);
        buffer.stroke_rect(gear_rect, 1, color_bgra::GOLD_FILIGREE);

        // 5. Accuracy pill (top-right near gear)
        let acc_rect = PhysicalRect::new(gear_rect.x - 36, rect.y + 6, 32, 14);
        buffer.fill_rect(acc_rect, color_bgra::LEATHER_DARK);
        buffer.stroke_rect(acc_rect, 1, color_bgra::PARCHMENT_BORDER);

        // 6. Title ribbon banner
        let banner_h = 18;
        let banner_rect = PhysicalRect::new(
            rect.x + 6,
            rect.y + 30,
            rect.width.saturating_sub(12),
            banner_h,
        );
        buffer.fill_rect(banner_rect, school_color);
        buffer.stroke_rect(banner_rect, 1, color_bgra::GOLD_FILIGREE);

        // 7. Center artwork preview area
        let art_top = banner_rect.bottom() + 4;
        let art_h = (rect.height / 3).max(20).min(60);
        let art_rect = PhysicalRect::new(rect.x + 8, art_top, rect.width.saturating_sub(16), art_h);
        buffer.fill_rect(art_rect, [180, 210, 225, 255]); // Subtle parchment contrast
        buffer.stroke_rect(art_rect, 1, color_bgra::PARCHMENT_BORDER);
        // Center emblem diamond
        let art_cx = art_rect.x + (art_rect.width as i32) / 2;
        let art_cy = art_rect.y + (art_rect.height as i32) / 2;
        buffer.fill_circle(art_cx, art_cy, 6, school_color);

        // 8. Description runes text box
        let desc_top = art_rect.bottom() + 4;
        let desc_h = (rect.bottom() - desc_top - 6).max(10) as u32;
        let desc_rect =
            PhysicalRect::new(rect.x + 6, desc_top, rect.width.saturating_sub(12), desc_h);
        buffer.fill_rect(desc_rect, color_bgra::PARCHMENT_TEXT_BOX);
        buffer.stroke_rect(desc_rect, 1, color_bgra::PARCHMENT_BORDER);
    }

    /// Renders the Back face of a card featuring Studio 5000 Ladder Logic diagram.
    pub fn render_card_back(
        buffer: &mut OverlayFrameBuffer,
        card: &SpellbookCard,
        rect: PhysicalRect,
        is_selected: bool,
    ) {
        // 1. Dark blueprint background
        buffer.fill_rect(rect, color_bgra::BLUEPRINT_BG);
        let border_stroke = if is_selected { 3 } else { 2 };
        let border_color = if is_selected {
            color_bgra::GOLD_FILIGREE
        } else {
            color_bgra::BLUEPRINT_BORDER
        };
        buffer.stroke_rect(rect, border_stroke, border_color);

        // 2. Blueprint header bar
        let header_rect =
            PhysicalRect::new(rect.x + 4, rect.y + 4, rect.width.saturating_sub(8), 20);
        buffer.fill_rect(header_rect, [75, 45, 20, 255]);
        buffer.stroke_rect(header_rect, 1, color_bgra::BLUEPRINT_BORDER);

        // 3. Flip button on top-right of header
        let flip_w = 40;
        let flip_rect = PhysicalRect::new(
            header_rect.right() - flip_w - 2,
            header_rect.y + 2,
            flip_w as u32,
            16,
        );
        buffer.fill_rect(flip_rect, [185, 128, 41, 255]);
        buffer.stroke_rect(flip_rect, 1, color_bgra::WHITE);

        // 4. Studio 5000 Power Rails
        let rail_top = header_rect.bottom() + 10;
        let rail_bottom = rect.bottom() - 8;
        let l1_x = rect.x + 18;
        let l2_x = rect.right() - 18;

        if rail_bottom > rail_top + 10 && l2_x > l1_x + 20 {
            // Left Rail (L1 24VDC, energized emerald green)
            buffer.draw_line(
                l1_x,
                rail_top,
                l1_x,
                rail_bottom,
                3,
                color_bgra::POWER_RAIL_L1,
            );

            // Right Rail (L2 COM, neutral slate gray)
            buffer.draw_line(
                l2_x,
                rail_top,
                l2_x,
                rail_bottom,
                3,
                color_bgra::RETURN_RAIL_L2,
            );

            // 5. Ladder Rungs
            let rung_count = card.ladder_rungs.len().max(1).min(4);
            let rung_spacing = ((rail_bottom - rail_top) / (rung_count as i32 + 1)).max(15);

            for i in 0..rung_count {
                let rung_y = rail_top + ((i as i32 + 1) * rung_spacing);
                // Horizontal signal wire
                buffer.draw_line(l1_x, rung_y, l2_x, rung_y, 2, color_bgra::RUNG_WIRE);

                // Contact glyph indicator near left rail
                let contact_x = l1_x + 25;
                buffer.stroke_rect(
                    PhysicalRect::new(contact_x - 6, rung_y - 6, 12, 12),
                    2,
                    color_bgra::POWER_RAIL_L1,
                );

                // Coil glyph indicator near right rail
                let coil_x = l2_x - 25;
                buffer.stroke_circle(coil_x, rung_y, 6, 2, color_bgra::POWER_RAIL_L1);
            }
        }
    }

    /// Renders the entire two-page `SpellbookFolio` spread into the specified bounds.
    pub fn render_folio(
        buffer: &mut OverlayFrameBuffer,
        folio: &SpellbookFolio,
        bounds: PhysicalRect,
    ) {
        if bounds.width < 100 || bounds.height < 100 {
            return;
        }

        // 1. Outer Leather Book Cover
        buffer.fill_rect(bounds, color_bgra::LEATHER_COVER);
        buffer.stroke_rect(bounds, 3, color_bgra::GOLD_FILIGREE);

        // Center spine line
        let center_x = bounds.x + (bounds.width as i32) / 2;
        buffer.draw_line(
            center_x,
            bounds.y + 4,
            center_x,
            bounds.bottom() - 4,
            3,
            color_bgra::LEATHER_SPINE,
        );

        // 2. Header Bar with Tabs
        let header_rect = PhysicalRect::new(
            bounds.x + 8,
            bounds.y + 8,
            bounds.width.saturating_sub(16),
            28,
        );
        buffer.fill_rect(header_rect, color_bgra::LEATHER_DARK);
        buffer.stroke_rect(header_rect, 1, color_bgra::GOLD_FILIGREE);

        // Navigation Tabs along header
        let tabs = SpellbookTab::ALL;
        let tab_start_x = header_rect.x + 140;
        let tab_w = 75;
        let tab_h = 22;

        for (i, tab) in tabs.iter().enumerate() {
            let tx = tab_start_x + (i as i32 * (tab_w + 4));
            if tx + tab_w > header_rect.right() - 30 {
                break;
            }
            let tab_rect = PhysicalRect::new(tx, header_rect.y + 3, tab_w as u32, tab_h as u32);
            let is_active = *tab == folio.active_tab;

            let tab_fill = if is_active {
                color_bgra::PARCHMENT_FILL
            } else {
                [32, 20, 14, 255]
            };
            buffer.fill_rect(tab_rect, tab_fill);
            if is_active {
                buffer.stroke_rect(tab_rect, 2, color_bgra::GOLD_FILIGREE);
            }
        }

        // Close button [X] at top-right
        let close_rect = PhysicalRect::new(header_rect.right() - 24, header_rect.y + 3, 20, 20);
        buffer.fill_rect(close_rect, [43, 57, 192, 255]); // Crimson red
        buffer.stroke_rect(close_rect, 1, color_bgra::WHITE);

        // 3. Two-Page Spread Parchment Pages
        let page_top = header_rect.bottom() + 6;
        let page_bottom = bounds.bottom() - 36;
        let page_margin = 10;
        let spine_gap = 6;

        let page_w = ((center_x - spine_gap) - (bounds.x + page_margin)).max(20) as u32;
        let page_h = (page_bottom - page_top).max(20) as u32;

        let left_page = PhysicalRect::new(bounds.x + page_margin, page_top, page_w, page_h);
        let right_page = PhysicalRect::new(center_x + spine_gap, page_top, page_w, page_h);

        for page in &[left_page, right_page] {
            buffer.fill_rect(*page, color_bgra::PARCHMENT_FILL);
            buffer.stroke_rect(*page, 1, color_bgra::PARCHMENT_BORDER);
        }

        // 4. Cards Grid on Left and Right Pages
        if folio.active_tab == SpellbookTab::Deck {
            let cols = folio.layout.cols_per_page.max(1);
            let rows = folio.layout.rows_per_page.max(1);
            let slots_per_page = cols * rows;

            let spread_offset = folio.current_spread_index * slots_per_page * 2;

            // Render cards for left page
            let left_cards = if spread_offset < folio.cards.len() {
                let end = (spread_offset + slots_per_page).min(folio.cards.len());
                &folio.cards[spread_offset..end]
            } else {
                &[]
            };
            Self::render_page_cards(buffer, left_cards, left_page, cols, rows);

            // Render cards for right page
            let right_offset = spread_offset + slots_per_page;
            let right_cards = if right_offset < folio.cards.len() {
                let end = (right_offset + slots_per_page).min(folio.cards.len());
                &folio.cards[right_offset..end]
            } else {
                &[]
            };
            Self::render_page_cards(buffer, right_cards, right_page, cols, rows);
        }

        // 5. Footer Pagination Controls
        let footer_top = page_bottom + 4;
        let prev_rect = PhysicalRect::new(bounds.x + 14, footer_top, 80, 22);
        let next_rect = PhysicalRect::new(bounds.right() - 94, footer_top, 80, 22);

        buffer.fill_rect(prev_rect, color_bgra::LEATHER_COVER);
        buffer.stroke_rect(prev_rect, 1, color_bgra::GOLD_FILIGREE);

        buffer.fill_rect(next_rect, color_bgra::LEATHER_COVER);
        buffer.stroke_rect(next_rect, 1, color_bgra::GOLD_FILIGREE);
    }

    /// Internal helper to render card slots on a single page.
    fn render_page_cards(
        buffer: &mut OverlayFrameBuffer,
        cards: &[SpellbookCard],
        page: PhysicalRect,
        cols: usize,
        rows: usize,
    ) {
        let margin = 6;
        let slot_w =
            ((page.width as i32 - (margin * (cols as i32 + 1))) / cols as i32).max(10) as u32;
        let slot_h =
            ((page.height as i32 - (margin * (rows as i32 + 1))) / rows as i32).max(10) as u32;

        for (i, card) in cards.iter().enumerate() {
            let r = i / cols;
            let c = i % cols;
            if r >= rows {
                break;
            }

            let slot_x = page.x + margin + (c as i32 * (slot_w as i32 + margin));
            let slot_y = page.y + margin + (r as i32 * (slot_h as i32 + margin));
            let card_rect = PhysicalRect::new(slot_x, slot_y, slot_w, slot_h);

            Self::render_card(buffer, card, card_rect, false);
        }
    }

    /// Primary entry point: compositing all active overlay components from coordinator state.
    pub fn render_overlay_frame(
        coordinator: &DeckbookOverlayCoordinator,
        buffer: &mut OverlayFrameBuffer,
    ) {
        buffer.clear(color_bgra::TRANSPARENT);

        // 1. Render bottom-right Grimoire dock button if visible
        if coordinator.is_dock_visible {
            let dock_bounds = coordinator.dock_bounds();
            Self::render_dock_button(buffer, dock_bounds, false);
        }

        // 2. Render expanded Spellbook folio if open
        if coordinator.is_book_expanded {
            let book_bounds = coordinator.book_bounds();
            Self::render_folio(buffer, &coordinator.folio, book_bounds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_framebuffer_clear_and_set_pixel() {
        let mut fb = OverlayFrameBuffer::new(100, 100);
        assert_eq!(fb.pixels.len(), 100 * 100 * 4);
        assert_eq!(fb.pixels[0..4], [0, 0, 0, 0]);

        fb.clear(color_bgra::PARCHMENT_FILL);
        assert_eq!(fb.pixels[0..4], color_bgra::PARCHMENT_FILL);

        // Set pixel with full alpha
        fb.set_pixel(10, 10, color_bgra::GOLD_FILIGREE);
        let offset = (10 * 100 + 10) * 4;
        assert_eq!(fb.pixels[offset..offset + 4], color_bgra::GOLD_FILIGREE);
    }

    #[test]
    fn test_framebuffer_fill_and_stroke_rect() {
        let mut fb = OverlayFrameBuffer::new(200, 200);
        let rect = PhysicalRect::new(20, 20, 50, 50);

        fb.fill_rect(rect, color_bgra::LEATHER_COVER);
        let inside_offset = (25 * 200 + 25) * 4;
        assert_eq!(
            fb.pixels[inside_offset..inside_offset + 4],
            color_bgra::LEATHER_COVER
        );

        let outside_offset = (10 * 200 + 10) * 4;
        assert_eq!(fb.pixels[outside_offset..outside_offset + 4], [0, 0, 0, 0]);

        fb.stroke_rect(rect, 2, color_bgra::GOLD_FILIGREE);
        let border_offset = (20 * 200 + 20) * 4;
        assert_eq!(
            fb.pixels[border_offset..border_offset + 4],
            color_bgra::GOLD_FILIGREE
        );
    }

    #[test]
    fn test_framebuffer_circles_and_lines() {
        let mut fb = OverlayFrameBuffer::new(100, 100);
        fb.fill_circle(50, 50, 20, color_bgra::POWER_RAIL_L1);

        let center_offset = (50 * 100 + 50) * 4;
        assert_eq!(
            fb.pixels[center_offset..center_offset + 4],
            color_bgra::POWER_RAIL_L1
        );

        fb.draw_line(10, 10, 90, 10, 2, color_bgra::GOLD_BRIGHT);
        let line_offset = (10 * 100 + 50) * 4;
        assert_eq!(
            fb.pixels[line_offset..line_offset + 4],
            color_bgra::GOLD_BRIGHT
        );
    }

    #[test]
    fn test_render_dock_button_non_empty() {
        let mut fb = OverlayFrameBuffer::new(300, 300);
        let dock = PhysicalRect::new(200, 200, 52, 52);

        SoftwareOverlayRenderer::render_dock_button(&mut fb, dock, false);

        // Center pixel should be colored gold
        let cx = dock.x + 26;
        let cy = dock.y + 26;
        let offset = (cy as usize * 300 + cx as usize) * 4;
        assert_ne!(fb.pixels[offset + 3], 0);
    }

    #[test]
    fn test_render_card_front_and_back() {
        let mut fb = OverlayFrameBuffer::new(400, 400);
        let mut card = SpellbookCard::new("test", "Meteor Strike", 4, 85, CardSchool::Fire);
        let rect = PhysicalRect::new(50, 50, 150, 200);

        // Front face
        SoftwareOverlayRenderer::render_card(&mut fb, &card, rect, false);
        let front_center = ((rect.y + 100) as usize * 400 + (rect.x + 75) as usize) * 4;
        assert_ne!(fb.pixels[front_center + 3], 0);

        // Back face (Studio 5000 ladder logic)
        card.flip();
        fb.clear(color_bgra::TRANSPARENT);
        SoftwareOverlayRenderer::render_card(&mut fb, &card, rect, true);
        let back_center = ((rect.y + 100) as usize * 400 + (rect.x + 75) as usize) * 4;
        assert_ne!(fb.pixels[back_center + 3], 0);
    }

    #[test]
    fn test_render_overlay_frame_full_spread() {
        let mut coord = DeckbookOverlayCoordinator::with_default_folio(0x1000);
        let client = PhysicalRect::new(0, 0, 1280, 720);
        coord.tick(true, false, 0x1000, client, 96);
        coord.expand_book();

        let mut fb = OverlayFrameBuffer::new(1280, 720);
        SoftwareOverlayRenderer::render_overlay_frame(&coord, &mut fb);

        // Verify that pixels inside both dock button and book folio are populated
        let dock = coord.dock_bounds();
        let dock_offset = ((dock.y + 20) as usize * 1280 + (dock.x + 20) as usize) * 4;
        assert_ne!(fb.pixels[dock_offset + 3], 0);

        let book = coord.book_bounds();
        let book_offset = ((book.y + 100) as usize * 1280 + (book.x + 100) as usize) * 4;
        assert_ne!(fb.pixels[book_offset + 3], 0);
    }
}
