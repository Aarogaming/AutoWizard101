//! `spellbook_painter`: egui/eframe interactive painter for W101 Spellbook Folio & Studio 5000 Ladder Logic cards.
//!
//! Provides pixel-perfect visual rendering of:
//! 1. W101 Spell Cards (Front face):
//!    - Parchment background and authentic school border stroke / ribbon.
//!    - Pip cost orb (top-left circle with pip count or 'X').
//!    - Accuracy badge pill (top-right percentage, e.g. "100%", "85%").
//!    - Settings gear icon button (top-right corner) with interactive flip toggle.
//!    - School-tinted title ribbon banner.
//!    - Center artwork frame with school runes / glyphs.
//!    - Description rune tokens box formatting W101 bracket notation.
//! 2. Studio 5000 Ladder Logic (Back face):
//!    - Dark navy blueprint schematic background.
//!    - Left Power Rail (L1 24VDC, energized emerald green).
//!    - Right Return Rail (L2 COM, neutral slate gray).
//!    - Horizontal rung wires with continuity highlighting.
//!    - Contact symbols: `XIC` (-[ ]-), `XIO` (-[/]-), `CMP` (-[CMP]-).
//!    - Coil symbols: `OTE` (-( )-), `OTL` (-(L)-), `OTU` (-(U)-), `TON` (-[TON]-).
//!    - Flip button to flip back to the front face.
//! 3. W101 Spellbook Folio (Two-Page Spread):
//!    - Leather-bound arcane folio book with golden corner filigree and center spine.
//!    - Header bar with Maelstrom spiral seal icon, category navigation tabs (`Deck`, `Routines`, `Sensory`, `Locomotion`, `Supervisor`), and close button.
//!    - Two-page spread (Left Page and Right Page) containing 2x2 or 3x2 card slots.
//!    - Bottom page navigation (< Prev Page, Page X of Y, Next Page >).

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, Ui};
use maelstrom_core::folio::{
    CardFace, CardSchool, CompareOp, LadderCoil, LadderContact, SpellbookCard, SpellbookFolio,
    SpellbookTab,
};

/// Canonical color constants for the W101 Arcane Spellbook and Studio 5000 PLC theme.
pub const PARCHMENT_FILL: Color32 = Color32::from_rgb(0xF6, 0xEE, 0xD8);
pub const PARCHMENT_BORDER: Color32 = Color32::from_rgb(0xC8, 0xB6, 0x8C);
pub const PARCHMENT_TEXT_BOX: Color32 = Color32::from_rgb(0xFF, 0xFB, 0xEB);
pub const LEATHER_COVER: Color32 = Color32::from_rgb(0x3B, 0x22, 0x19);
pub const LEATHER_BORDER: Color32 = Color32::from_rgb(0x56, 0x33, 0x25);
pub const GOLD_FILIGREE: Color32 = Color32::from_rgb(0xD4, 0xAF, 0x37);
pub const BLUEPRINT_BG: Color32 = Color32::from_rgb(0x10, 0x1E, 0x2E);
pub const BLUEPRINT_BORDER: Color32 = Color32::from_rgb(0x34, 0x98, 0xDB);
pub const POWER_RAIL_LEFT: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
pub const RETURN_RAIL_RIGHT: Color32 = Color32::from_rgb(0x95, 0xA5, 0xA6);
pub const RUNG_WIRE: Color32 = Color32::from_rgb(0x34, 0x98, 0xDB);
pub const ENERGIZED_GLOW: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);

/// Converts a hex string (`#RRGGBB`, `RRGGBB`, `#RGB`, `#RRGGBBAA`) to `egui::Color32`.
pub fn hex_to_color32(hex: &str) -> Color32 {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    } else if clean.len() == 8 {
        if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
            u8::from_str_radix(&clean[6..8], 16),
        ) {
            return Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    } else if clean.len() == 3 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..1], 16),
            u8::from_str_radix(&clean[1..2], 16),
            u8::from_str_radix(&clean[2..3], 16),
        ) {
            return Color32::from_rgb(r * 17, g * 17, b * 17);
        }
    }
    Color32::WHITE
}

/// Resolves the theme color for a given `CardSchool`.
pub fn school_to_color(school: &CardSchool) -> Color32 {
    hex_to_color32(school.color_hex())
}

/// Interaction result from painting a single card.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardInteractionResult {
    /// True if the card body was clicked to select/inspect.
    pub clicked: bool,
    /// True if the settings gear or flip button was clicked to flip Front <-> Back.
    pub flipped: bool,
    /// Rung index clicked, if clicked on the back face.
    pub rung_index_clicked: Option<usize>,
}

/// Interaction result from painting the full two-page Spellbook Folio.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolioInteractionResult {
    /// Card ID clicked/selected, if any.
    pub selected_card_id: Option<String>,
    /// Card ID flipped (Front <-> Back), if any.
    pub flipped_card_id: Option<String>,
    /// Active tab switched by user click.
    pub active_tab_changed: Option<SpellbookTab>,
    /// Page navigation offset (-1 for prev, +1 for next).
    pub page_step: Option<i32>,
    /// Close button clicked.
    pub close_clicked: bool,
}

/// Painter utility for W101 Spellbook cards and folios.
pub struct SpellbookPainter;

impl SpellbookPainter {
    /// Paints an individual `SpellbookCard` in the specified rectangle.
    pub fn paint_card(
        ui: &mut Ui,
        card: &mut SpellbookCard,
        rect: Rect,
        is_selected: bool,
    ) -> CardInteractionResult {
        if rect.width() < 20.0 || rect.height() < 20.0 {
            return CardInteractionResult::default();
        }

        match card.face {
            CardFace::Front => Self::paint_card_front(ui, card, rect, is_selected),
            CardFace::Back => Self::paint_card_back(ui, card, rect, is_selected),
        }
    }

    /// Paints the Front face of a W101 spell card.
    pub fn paint_card_front(
        ui: &mut Ui,
        card: &mut SpellbookCard,
        rect: Rect,
        is_selected: bool,
    ) -> CardInteractionResult {
        let mut result = CardInteractionResult::default();
        let school_color = school_to_color(&card.school);

        // 1. Parchment card body fill
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), PARCHMENT_FILL);

        // 2. School-colored border frame
        let border_stroke = if is_selected {
            Stroke::new(3.0_f32, GOLD_FILIGREE)
        } else {
            Stroke::new(2.0_f32, school_color)
        };
        ui.painter()
            .rect_stroke(rect, Rounding::same(6.0), border_stroke);

        // 3. Pip cost orb (top-left circle)
        let pip_center = pos2(rect.min.x + 16.0, rect.min.y + 16.0);
        let pip_radius = 11.0;
        ui.painter()
            .circle_filled(pip_center, pip_radius, Color32::from_rgb(0x1B, 0x26, 0x3B));
        ui.painter()
            .circle_stroke(pip_center, pip_radius, Stroke::new(1.5_f32, GOLD_FILIGREE));
        let pip_str = if card.pip_cost == 0 {
            "0".to_string()
        } else {
            format!("{}", card.pip_cost)
        };
        ui.painter().text(
            pip_center,
            Align2::CENTER_CENTER,
            pip_str,
            FontId::proportional(12.0),
            Color32::from_rgb(0xF1, 0xC4, 0x0F),
        );

        // 4. Settings gear button (top-right corner)
        let gear_size = 20.0;
        let gear_rect = Rect::from_min_size(
            pos2(rect.max.x - gear_size - 4.0, rect.min.y + 4.0),
            vec2(gear_size, gear_size),
        );
        let gear_resp = ui.allocate_rect(gear_rect, Sense::click());
        let gear_hovered = gear_resp.hovered();
        if gear_hovered {
            ui.painter().rect_filled(
                gear_rect,
                Rounding::same(4.0),
                Color32::from_rgba_unmultiplied(212, 175, 55, 70),
            );
        }
        let gear_color = if gear_hovered {
            GOLD_FILIGREE
        } else {
            Color32::from_rgb(0x7F, 0x8C, 0x8D)
        };
        ui.painter().text(
            gear_rect.center(),
            Align2::CENTER_CENTER,
            "⚙",
            FontId::proportional(14.0),
            gear_color,
        );
        if gear_resp.clicked() {
            card.flip();
            result.flipped = true;
        }

        // 5. Accuracy percentage pill (between pip orb and gear)
        let acc_width = 38.0;
        let acc_height = 16.0;
        let acc_rect = Rect::from_min_size(
            pos2(gear_rect.min.x - acc_width - 4.0, rect.min.y + 6.0),
            vec2(acc_width, acc_height),
        );
        ui.painter().rect_filled(
            acc_rect,
            Rounding::same(6.0),
            Color32::from_rgb(0x27, 0x37, 0x46),
        );
        ui.painter().rect_stroke(
            acc_rect,
            Rounding::same(6.0),
            Stroke::new(1.0_f32, Color32::from_rgb(0x7F, 0x8C, 0x8D)),
        );
        ui.painter().text(
            acc_rect.center(),
            Align2::CENTER_CENTER,
            format!("{}%", card.accuracy_pct),
            FontId::monospace(10.0),
            Color32::WHITE,
        );

        // 6. Title ribbon banner
        let banner_rect = Rect::from_min_max(
            pos2(rect.min.x + 6.0, rect.min.y + 32.0),
            pos2(rect.max.x - 6.0, (rect.min.y + 54.0).min(rect.max.y - 40.0)),
        );
        if banner_rect.height() > 8.0 {
            ui.painter()
                .rect_filled(banner_rect, Rounding::same(4.0), school_color);
            ui.painter().rect_stroke(
                banner_rect,
                Rounding::same(4.0),
                Stroke::new(1.0_f32, GOLD_FILIGREE),
            );
            ui.painter().text(
                banner_rect.center(),
                Align2::CENTER_CENTER,
                &card.title,
                FontId::proportional(11.0),
                Color32::WHITE,
            );
        }

        // 7. Artwork preview frame
        let art_top = banner_rect.max.y + 4.0;
        let art_bottom = (art_top + 50.0).min(rect.max.y - 50.0);
        if art_bottom > art_top + 10.0 {
            let art_rect = Rect::from_min_max(
                pos2(rect.min.x + 8.0, art_top),
                pos2(rect.max.x - 8.0, art_bottom),
            );
            ui.painter().rect_filled(
                art_rect,
                Rounding::same(3.0),
                Color32::from_rgb(0xE8, 0xDF, 0xC8),
            );
            ui.painter().rect_stroke(
                art_rect,
                Rounding::same(3.0),
                Stroke::new(1.0_f32, PARCHMENT_BORDER),
            );
            let emblem = format!("✦ {} ✦", card.school.title());
            ui.painter().text(
                art_rect.center(),
                Align2::CENTER_CENTER,
                emblem,
                FontId::proportional(11.0),
                school_color,
            );
        }

        // 8. Description / Rune Tokens Box
        let desc_top = (art_bottom + 4.0).min(rect.max.y - 30.0);
        let desc_rect = Rect::from_min_max(
            pos2(rect.min.x + 6.0, desc_top),
            pos2(rect.max.x - 6.0, rect.max.y - 6.0),
        );
        if desc_rect.height() > 10.0 {
            ui.painter()
                .rect_filled(desc_rect, Rounding::same(4.0), PARCHMENT_TEXT_BOX);
            ui.painter().rect_stroke(
                desc_rect,
                Rounding::same(4.0),
                Stroke::new(1.0_f32, PARCHMENT_BORDER),
            );

            let tokens_text = if card.description_tokens.is_empty() {
                "[No runes configured]".to_string()
            } else {
                card.description_tokens
                    .iter()
                    .take(3)
                    .map(|t| t.to_markup())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            ui.painter().text(
                pos2(desc_rect.min.x + 6.0, desc_rect.min.y + 6.0),
                Align2::LEFT_TOP,
                tokens_text,
                FontId::proportional(10.0),
                Color32::from_rgb(0x2C, 0x3E, 0x50),
            );
        }

        // 9. Card body click response
        let card_resp = ui.allocate_rect(rect, Sense::click());
        if card_resp.clicked() && !gear_resp.clicked() {
            result.clicked = true;
        }

        result
    }

    /// Paints the Back face of a card featuring Studio 5000 Ladder Logic diagram.
    pub fn paint_card_back(
        ui: &mut Ui,
        card: &mut SpellbookCard,
        rect: Rect,
        is_selected: bool,
    ) -> CardInteractionResult {
        let mut result = CardInteractionResult::default();

        // 1. Dark blueprint background
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), BLUEPRINT_BG);
        let border_stroke = if is_selected {
            Stroke::new(2.5_f32, GOLD_FILIGREE)
        } else {
            Stroke::new(1.5_f32, BLUEPRINT_BORDER)
        };
        ui.painter()
            .rect_stroke(rect, Rounding::same(6.0), border_stroke);

        // 2. Blueprint header bar
        let header_rect = Rect::from_min_max(
            pos2(rect.min.x + 5.0, rect.min.y + 5.0),
            pos2(rect.max.x - 5.0, rect.min.y + 26.0),
        );
        ui.painter().rect_filled(
            header_rect,
            Rounding::same(3.0),
            Color32::from_rgb(0x1B, 0x3A, 0x57),
        );
        ui.painter().text(
            pos2(header_rect.min.x + 6.0, header_rect.center().y),
            Align2::LEFT_CENTER,
            format!("PLC: {}", card.title),
            FontId::monospace(10.0),
            Color32::from_rgb(0x00, 0xD2, 0xD3),
        );

        // 3. Flip button (top-right of header)
        let flip_rect = Rect::from_min_size(
            pos2(header_rect.max.x - 52.0, header_rect.min.y + 2.0),
            vec2(50.0, 17.0),
        );
        let flip_resp = ui.allocate_rect(flip_rect, Sense::click());
        let flip_hovered = flip_resp.hovered();
        ui.painter().rect_filled(
            flip_rect,
            Rounding::same(3.0),
            if flip_hovered {
                Color32::from_rgb(0x29, 0x80, 0xB9)
            } else {
                Color32::from_rgb(0x1F, 0x4B, 0x73)
            },
        );
        ui.painter().text(
            flip_rect.center(),
            Align2::CENTER_CENTER,
            "⟲ Front",
            FontId::proportional(10.0),
            Color32::WHITE,
        );
        if flip_resp.clicked() {
            card.flip();
            result.flipped = true;
        }

        // 4. Studio 5000 Power Rails
        let rail_top = header_rect.max.y + 12.0;
        let rail_bottom = rect.max.y - 8.0;
        let l1_x = rect.min.x + 22.0;
        let l2_x = rect.max.x - 22.0;

        if rail_bottom > rail_top + 10.0 && l2_x > l1_x + 30.0 {
            // Left Rail (L1 24VDC)
            ui.painter().line_segment(
                [pos2(l1_x, rail_top), pos2(l1_x, rail_bottom)],
                Stroke::new(3.0_f32, POWER_RAIL_LEFT),
            );
            ui.painter().text(
                pos2(l1_x, rail_top - 6.0),
                Align2::CENTER_BOTTOM,
                "L1",
                FontId::monospace(9.0),
                POWER_RAIL_LEFT,
            );

            // Right Rail (L2 COM)
            ui.painter().line_segment(
                [pos2(l2_x, rail_top), pos2(l2_x, rail_bottom)],
                Stroke::new(3.0_f32, RETURN_RAIL_RIGHT),
            );
            ui.painter().text(
                pos2(l2_x, rail_top - 6.0),
                Align2::CENTER_BOTTOM,
                "L2",
                FontId::monospace(9.0),
                RETURN_RAIL_RIGHT,
            );

            // 5. Ladder Rungs
            if card.ladder_rungs.is_empty() {
                // Default continuity rung
                let mid_y = (rail_top + rail_bottom) * 0.5;
                ui.painter().line_segment(
                    [pos2(l1_x, mid_y), pos2(l2_x, mid_y)],
                    Stroke::new(1.5_f32, RUNG_WIRE),
                );
                ui.painter().text(
                    pos2((l1_x + l2_x) * 0.5, mid_y - 8.0),
                    Align2::CENTER_BOTTOM,
                    "[Continuous Pass-Through]",
                    FontId::monospace(9.0),
                    Color32::from_rgb(0x7F, 0x8C, 0x8D),
                );
            } else {
                for (i, rung) in card.ladder_rungs.iter().enumerate() {
                    let rung_y = rail_top + 20.0 + (i as f32 * 46.0);
                    if rung_y + 10.0 > rail_bottom {
                        break;
                    }

                    // Rung index indicator
                    ui.painter().text(
                        pos2(l1_x - 4.0, rung_y),
                        Align2::RIGHT_CENTER,
                        format!("R{:02}", rung.rung_index),
                        FontId::monospace(8.0),
                        Color32::from_rgb(0x00, 0xD2, 0xD3),
                    );

                    // Comment line above rung wire
                    let comment_preview = if rung.comment.len() > 24 {
                        format!("{}...", &rung.comment[0..21])
                    } else {
                        rung.comment.clone()
                    };
                    ui.painter().text(
                        pos2(l1_x + 8.0, rung_y - 12.0),
                        Align2::LEFT_BOTTOM,
                        format!("// {}", comment_preview),
                        FontId::proportional(9.0),
                        Color32::from_rgb(0x7F, 0x8C, 0x8D),
                    );

                    // Horizontal rung wire
                    ui.painter().line_segment(
                        [pos2(l1_x, rung_y), pos2(l2_x, rung_y)],
                        Stroke::new(1.5_f32, RUNG_WIRE),
                    );

                    // Contact symbol (first contact)
                    if let Some(contact) = rung.contacts.first() {
                        let cx = l1_x + 35.0;
                        match contact {
                            LadderContact::Xic { tag } => {
                                ui.painter().text(
                                    pos2(cx, rung_y),
                                    Align2::CENTER_CENTER,
                                    "-[ ]-",
                                    FontId::monospace(11.0),
                                    ENERGIZED_GLOW,
                                );
                                let short_tag = tag.split('.').last().unwrap_or(tag);
                                ui.painter().text(
                                    pos2(cx, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    short_tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderContact::Xio { tag } => {
                                ui.painter().text(
                                    pos2(cx, rung_y),
                                    Align2::CENTER_CENTER,
                                    "-[/]-",
                                    FontId::monospace(11.0),
                                    Color32::from_rgb(0xE7, 0x4C, 0x3C),
                                );
                                let short_tag = tag.split('.').last().unwrap_or(tag);
                                ui.painter().text(
                                    pos2(cx, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    short_tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderContact::Compare { tag, op, threshold } => {
                                let op_sym = match op {
                                    CompareOp::Equal => "==",
                                    CompareOp::NotEqual => "!=",
                                    CompareOp::Greater => ">",
                                    CompareOp::GreaterEqual => ">=",
                                    CompareOp::Less => "<",
                                    CompareOp::LessEqual => "<=",
                                };
                                ui.painter().text(
                                    pos2(cx, rung_y),
                                    Align2::CENTER_CENTER,
                                    format!("-[CMP {} {}]-", op_sym, threshold),
                                    FontId::monospace(9.0),
                                    Color32::from_rgb(0xF1, 0xC4, 0x0F),
                                );
                                ui.painter().text(
                                    pos2(cx, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderContact::CompareTags { tag, op, other } => {
                                ui.painter().text(
                                    pos2(cx, rung_y),
                                    Align2::CENTER_CENTER,
                                    format!("-[CMP {} {other}]-", op.symbol()),
                                    FontId::monospace(9.0),
                                    Color32::from_rgb(0xF1, 0xC4, 0x0F),
                                );
                                ui.painter().text(
                                    pos2(cx, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                        }
                    }

                    // Coil symbol (first coil)
                    if let Some(coil) = rung.coils.first() {
                        let coil_x = l2_x - 35.0;
                        match coil {
                            LadderCoil::Ote { tag } => {
                                ui.painter().text(
                                    pos2(coil_x, rung_y),
                                    Align2::CENTER_CENTER,
                                    "-( )-",
                                    FontId::monospace(11.0),
                                    ENERGIZED_GLOW,
                                );
                                let short_tag = tag.split('.').last().unwrap_or(tag);
                                ui.painter().text(
                                    pos2(coil_x, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    short_tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderCoil::Otl { tag } => {
                                ui.painter().text(
                                    pos2(coil_x, rung_y),
                                    Align2::CENTER_CENTER,
                                    "-(L)-",
                                    FontId::monospace(11.0),
                                    Color32::from_rgb(0xF3, 0x9C, 0x12),
                                );
                                ui.painter().text(
                                    pos2(coil_x, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderCoil::Otu { tag } => {
                                ui.painter().text(
                                    pos2(coil_x, rung_y),
                                    Align2::CENTER_CENTER,
                                    "-(U)-",
                                    FontId::monospace(11.0),
                                    Color32::from_rgb(0x9B, 0x59, 0xB6),
                                );
                                ui.painter().text(
                                    pos2(coil_x, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderCoil::Ton {
                                timer_tag,
                                preset_ms,
                                ..
                            } => {
                                ui.painter().text(
                                    pos2(coil_x, rung_y),
                                    Align2::CENTER_CENTER,
                                    format!("-[TON: {}ms]-", preset_ms),
                                    FontId::monospace(9.0),
                                    Color32::from_rgb(0x00, 0xD2, 0xD3),
                                );
                                ui.painter().text(
                                    pos2(coil_x, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    timer_tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderCoil::Ctu {
                                counter_tag,
                                preset,
                            } => {
                                ui.painter().text(
                                    pos2(coil_x, rung_y),
                                    Align2::CENTER_CENTER,
                                    format!("-[CTU: {preset}]-"),
                                    FontId::monospace(9.0),
                                    Color32::from_rgb(0x00, 0xD2, 0xD3),
                                );
                                ui.painter().text(
                                    pos2(coil_x, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    counter_tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                            LadderCoil::Res { counter_tag } => {
                                ui.painter().text(
                                    pos2(coil_x, rung_y),
                                    Align2::CENTER_CENTER,
                                    "-(RES)-",
                                    FontId::monospace(9.0),
                                    Color32::from_rgb(0x00, 0xD2, 0xD3),
                                );
                                ui.painter().text(
                                    pos2(coil_x, rung_y - 8.0),
                                    Align2::CENTER_BOTTOM,
                                    counter_tag,
                                    FontId::monospace(8.0),
                                    Color32::WHITE,
                                );
                            }
                        }
                    }
                }
            }
        }

        // 6. Card body click response
        let card_resp = ui.allocate_rect(rect, Sense::click());
        if card_resp.clicked() && !flip_resp.clicked() {
            result.clicked = true;
        }

        result
    }

    /// Paints the entire two-page `SpellbookFolio` spread into the specified viewport rect.
    pub fn paint_folio(
        ui: &mut Ui,
        folio: &mut SpellbookFolio,
        available_rect: Rect,
    ) -> FolioInteractionResult {
        let mut result = FolioInteractionResult::default();

        if available_rect.width() < 100.0 || available_rect.height() < 100.0 {
            return result;
        }

        // 1. Leather Book Cover outer frame
        ui.painter()
            .rect_filled(available_rect, Rounding::same(8.0), LEATHER_COVER);
        ui.painter().rect_stroke(
            available_rect,
            Rounding::same(8.0),
            Stroke::new(2.5_f32, GOLD_FILIGREE),
        );

        // Center spine line
        let center_x = available_rect.center().x;
        ui.painter().line_segment(
            [
                pos2(center_x, available_rect.min.y + 4.0),
                pos2(center_x, available_rect.max.y - 4.0),
            ],
            Stroke::new(3.0_f32, LEATHER_BORDER),
        );

        // 2. Header Bar (Ribbon, Tabs, Spiral Icon, Close Button)
        let header_rect = Rect::from_min_max(
            pos2(available_rect.min.x + 8.0, available_rect.min.y + 8.0),
            pos2(available_rect.max.x - 8.0, available_rect.min.y + 38.0),
        );
        ui.painter().rect_filled(
            header_rect,
            Rounding::same(4.0),
            Color32::from_rgb(0x23, 0x14, 0x0E),
        );
        ui.painter().rect_stroke(
            header_rect,
            Rounding::same(4.0),
            Stroke::new(1.0_f32, GOLD_FILIGREE),
        );

        // Spiral seal icon / branding
        ui.painter().text(
            pos2(header_rect.min.x + 8.0, header_rect.center().y),
            Align2::LEFT_CENTER,
            "🌀 Maelstrom Folio",
            FontId::proportional(13.0),
            GOLD_FILIGREE,
        );

        // Navigation Tabs along header
        let tabs = SpellbookTab::ALL;
        let tab_start_x = header_rect.min.x + 160.0;
        let tab_width = 85.0;
        let tab_spacing = 4.0;

        for (i, tab) in tabs.iter().enumerate() {
            let tx = tab_start_x + (i as f32 * (tab_width + tab_spacing));
            if tx + tab_width > header_rect.max.x - 40.0 {
                break;
            }
            let tab_rect =
                Rect::from_min_size(pos2(tx, header_rect.min.y + 3.0), vec2(tab_width, 24.0));
            let is_active = *tab == folio.active_tab;
            let tab_resp = ui.allocate_rect(tab_rect, Sense::click());

            let bg_color = if is_active {
                PARCHMENT_FILL
            } else if tab_resp.hovered() {
                Color32::from_rgb(0x4A, 0x2A, 0x1E)
            } else {
                Color32::from_rgb(0x32, 0x1C, 0x14)
            };
            let text_color = if is_active {
                Color32::from_rgb(0x2C, 0x3E, 0x50)
            } else {
                GOLD_FILIGREE
            };

            ui.painter()
                .rect_filled(tab_rect, Rounding::same(4.0), bg_color);
            if is_active {
                ui.painter().rect_stroke(
                    tab_rect,
                    Rounding::same(4.0),
                    Stroke::new(1.5_f32, GOLD_FILIGREE),
                );
            }
            ui.painter().text(
                tab_rect.center(),
                Align2::CENTER_CENTER,
                tab.label(),
                FontId::proportional(10.0),
                text_color,
            );

            if tab_resp.clicked() {
                folio.active_tab = *tab;
                result.active_tab_changed = Some(*tab);
            }
        }

        // Close button [X] at top-right
        let close_rect = Rect::from_min_size(
            pos2(header_rect.max.x - 26.0, header_rect.min.y + 4.0),
            vec2(22.0, 22.0),
        );
        let close_resp = ui.allocate_rect(close_rect, Sense::click());
        if close_resp.hovered() {
            ui.painter().rect_filled(
                close_rect,
                Rounding::same(3.0),
                Color32::from_rgb(0xC0, 0x39, 0x2B),
            );
        }
        ui.painter().text(
            close_rect.center(),
            Align2::CENTER_CENTER,
            "✕",
            FontId::proportional(13.0),
            Color32::WHITE,
        );
        if close_resp.clicked() {
            result.close_clicked = true;
        }

        // 3. Two-Page Spread Area
        let page_top = header_rect.max.y + 6.0;
        let page_bottom = available_rect.max.y - 36.0;
        let page_margin = 10.0;
        let spine_gap = 6.0;

        let left_page_rect = Rect::from_min_max(
            pos2(available_rect.min.x + page_margin, page_top),
            pos2(center_x - spine_gap, page_bottom),
        );
        let right_page_rect = Rect::from_min_max(
            pos2(center_x + spine_gap, page_top),
            pos2(available_rect.max.x - page_margin, page_bottom),
        );

        // Render Left & Right parchment pages
        for page_rect in &[left_page_rect, right_page_rect] {
            ui.painter()
                .rect_filled(*page_rect, Rounding::same(4.0), PARCHMENT_FILL);
            ui.painter().rect_stroke(
                *page_rect,
                Rounding::same(4.0),
                Stroke::new(1.0_f32, PARCHMENT_BORDER),
            );
        }

        // 4. Content Area Based on Active Tab
        if folio.active_tab == SpellbookTab::Deck {
            // Render 2x2 grid of cards on Left and Right pages
            let cols = folio.layout.cols_per_page.max(1);
            let rows = folio.layout.rows_per_page.max(1);
            let slots_per_page = cols * rows;

            let spread_offset = folio.current_spread_index * slots_per_page * 2;

            // Render cards for left page
            let left_cards_slice = if spread_offset < folio.cards.len() {
                let end = (spread_offset + slots_per_page).min(folio.cards.len());
                &mut folio.cards[spread_offset..end]
            } else {
                &mut [][..]
            };
            Self::paint_page_card_grid(
                ui,
                left_cards_slice,
                left_page_rect,
                cols,
                rows,
                &mut result,
            );

            // Render cards for right page
            let right_offset = spread_offset + slots_per_page;
            let right_cards_slice = if right_offset < folio.cards.len() {
                let end = (right_offset + slots_per_page).min(folio.cards.len());
                &mut folio.cards[right_offset..end]
            } else {
                &mut [][..]
            };
            Self::paint_page_card_grid(
                ui,
                right_cards_slice,
                right_page_rect,
                cols,
                rows,
                &mut result,
            );
        } else {
            // Diagnostic view for non-deck tabs
            let tab_title = folio.active_tab.label();
            ui.painter().text(
                left_page_rect.center(),
                Align2::CENTER_CENTER,
                format!(
                    "Arcane Module: {}\n(Active Controller Telemetry)",
                    tab_title
                ),
                FontId::proportional(14.0),
                Color32::from_rgb(0x3B, 0x22, 0x19),
            );
            ui.painter().text(
                right_page_rect.center(),
                Align2::CENTER_CENTER,
                "Ready for Live Calibration\n[Inverted Safety: Hazard Evasive Enabled]",
                FontId::monospace(12.0),
                Color32::from_rgb(0x27, 0xAE, 0x60),
            );
        }

        // 5. Footer Pagination Controls
        let footer_top = page_bottom + 4.0;
        let prev_rect = Rect::from_min_size(
            pos2(available_rect.min.x + 12.0, footer_top),
            vec2(90.0, 24.0),
        );
        let next_rect = Rect::from_min_size(
            pos2(available_rect.max.x - 102.0, footer_top),
            vec2(90.0, 24.0),
        );

        let can_prev = folio.current_spread_index > 0;
        let can_next = folio.current_spread_index + 1 < folio.total_spreads();

        // Prev Button
        let prev_resp = ui.allocate_rect(prev_rect, Sense::click());
        let prev_bg = if !can_prev {
            Color32::from_rgb(0x2A, 0x1A, 0x14)
        } else if prev_resp.hovered() {
            Color32::from_rgb(0x5A, 0x3A, 0x2E)
        } else {
            Color32::from_rgb(0x3B, 0x22, 0x19)
        };
        ui.painter()
            .rect_filled(prev_rect, Rounding::same(4.0), prev_bg);
        ui.painter().text(
            prev_rect.center(),
            Align2::CENTER_CENTER,
            "‹ Prev Page",
            FontId::proportional(11.0),
            if can_prev {
                GOLD_FILIGREE
            } else {
                Color32::GRAY
            },
        );
        if can_prev && prev_resp.clicked() {
            folio.current_spread_index -= 1;
            result.page_step = Some(-1);
        }

        // Page Indicator in center
        let total_pages = folio.total_spreads() * 2;
        let cur_left_page = folio.current_spread_index * 2 + 1;
        let cur_right_page = cur_left_page + 1;
        let page_text = format!(
            "Pages {} - {} of {}",
            cur_left_page, cur_right_page, total_pages
        );
        ui.painter().text(
            pos2(center_x, footer_top + 12.0),
            Align2::CENTER_CENTER,
            page_text,
            FontId::proportional(12.0),
            GOLD_FILIGREE,
        );

        // Next Button
        let next_resp = ui.allocate_rect(next_rect, Sense::click());
        let next_bg = if !can_next {
            Color32::from_rgb(0x2A, 0x1A, 0x14)
        } else if next_resp.hovered() {
            Color32::from_rgb(0x5A, 0x3A, 0x2E)
        } else {
            Color32::from_rgb(0x3B, 0x22, 0x19)
        };
        ui.painter()
            .rect_filled(next_rect, Rounding::same(4.0), next_bg);
        ui.painter().text(
            next_rect.center(),
            Align2::CENTER_CENTER,
            "Next Page ›",
            FontId::proportional(11.0),
            if can_next {
                GOLD_FILIGREE
            } else {
                Color32::GRAY
            },
        );
        if can_next && next_resp.clicked() {
            folio.current_spread_index += 1;
            result.page_step = Some(1);
        }

        result
    }

    /// Internal helper to lay out and paint a grid of cards onto a single page rectangle.
    fn paint_page_card_grid(
        ui: &mut Ui,
        cards: &mut [SpellbookCard],
        page_rect: Rect,
        cols: usize,
        rows: usize,
        folio_result: &mut FolioInteractionResult,
    ) {
        let margin_x = 8.0;
        let margin_y = 8.0;
        let slot_w = (page_rect.width() - (margin_x * (cols as f32 + 1.0))) / cols as f32;
        let slot_h = (page_rect.height() - (margin_y * (rows as f32 + 1.0))) / rows as f32;

        if slot_w < 20.0 || slot_h < 20.0 {
            return;
        }

        for (idx, card) in cards.iter_mut().enumerate() {
            let r = idx / cols;
            let c = idx % cols;
            if r >= rows {
                break;
            }

            let slot_x = page_rect.min.x + margin_x + (c as f32 * (slot_w + margin_x));
            let slot_y = page_rect.min.y + margin_y + (r as f32 * (slot_h + margin_y));
            let slot_rect = Rect::from_min_size(pos2(slot_x, slot_y), vec2(slot_w, slot_h));

            let card_res = Self::paint_card(ui, card, slot_rect, false);
            if card_res.clicked {
                folio_result.selected_card_id = Some(card.id.clone());
            }
            if card_res.flipped {
                folio_result.flipped_card_id = Some(card.id.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput};
    use maelstrom_core::folio::{CardRuneToken, CardSchool, LadderCoil, LadderContact, LadderRung};

    #[test]
    fn test_hex_to_color32_parsing() {
        assert_eq!(
            hex_to_color32("#D63312"),
            Color32::from_rgb(0xD6, 0x33, 0x12)
        );
        assert_eq!(
            hex_to_color32("52B2CF"),
            Color32::from_rgb(0x52, 0xB2, 0xCF)
        );
        assert_eq!(hex_to_color32("#FFF"), Color32::from_rgb(255, 255, 255));
        assert_eq!(hex_to_color32("invalid"), Color32::WHITE);
    }

    #[test]
    fn test_school_to_color_coverage() {
        let schools = [
            CardSchool::Fire,
            CardSchool::Ice,
            CardSchool::Storm,
            CardSchool::Myth,
            CardSchool::Life,
            CardSchool::Death,
            CardSchool::Balance,
        ];
        for s in schools {
            let c = school_to_color(&s);
            assert_ne!(c, Color32::TRANSPARENT);
        }
    }

    #[test]
    fn test_card_flip_and_render_headless() {
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut card =
                    SpellbookCard::new("test_card", "Meteor Strike", 4, 85, CardSchool::Fire);
                card.add_token(CardRuneToken::KeyPulse {
                    key: "W".into(),
                    duration_ms: 250,
                });
                card.add_rung(
                    LadderRung::new(0, "Test Rung")
                        .with_contact(LadderContact::Xic {
                            tag: "in_range".into(),
                        })
                        .with_coil(LadderCoil::Ote {
                            tag: "fire_pulse".into(),
                        }),
                );

                assert_eq!(card.face, CardFace::Front);
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(150.0, 200.0));
                let res = SpellbookPainter::paint_card(ui, &mut card, rect, false);
                assert!(!res.flipped);

                // Flip to back
                card.flip();
                assert_eq!(card.face, CardFace::Back);
                let res_back = SpellbookPainter::paint_card(ui, &mut card, rect, true);
                assert!(!res_back.flipped);
            });
        });
    }

    #[test]
    fn test_folio_render_and_tabs_headless() {
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let cards = vec![
                    SpellbookCard::new("c1", "Card 1", 1, 100, CardSchool::Fire),
                    SpellbookCard::new("c2", "Card 2", 2, 90, CardSchool::Ice),
                    SpellbookCard::new("c3", "Card 3", 3, 80, CardSchool::Storm),
                    SpellbookCard::new("c4", "Card 4", 4, 75, CardSchool::Life),
                ];
                let mut folio = SpellbookFolio::new(cards);
                assert_eq!(folio.active_tab, SpellbookTab::Deck);
                assert_eq!(folio.current_spread_index, 0);

                let folio_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
                let res = SpellbookPainter::paint_folio(ui, &mut folio, folio_rect);
                assert!(!res.close_clicked);
                assert_eq!(folio.total_spreads(), 1);
            });
        });
    }
}
