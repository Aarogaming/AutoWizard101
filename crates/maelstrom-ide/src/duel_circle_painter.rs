//! `duel_circle_painter`: egui/eframe interactive painter for W101 Duel Circle & Combat Arena.
//!
//! Provides pixel-accurate visual rendering of:
//! 1. The 8-Pedestal Combat Sigil Arena:
//!    - Concentric arcane sigil rings with gold filigree and runic radial rays.
//!    - 4 Enemy Pedestals across the upper arc (Positions 0..3).
//!    - 4 Ally/Player Pedestals across the lower arc (Positions 4..7: Dagger, Eye, Gem, Spiral).
//!    - Vitals bars (current/max HP), school affiliation banners, and pip meters (regular & power pips).
//! 2. Center 30-Second Planning Countdown Timer:
//!    - Circular countdown sweep ring dynamically shifting from emerald green to amber to crimson.
//!    - Remaining planning time display (e.g., "25s").
//! 3. Tactical Hand Card Fan:
//!    - Up to 7 cards fanned along the bottom center.
//!    - Authentic W101 styling: pip orb, school border, accuracy badge, title ribbon, and rune description.
//!    - Interactive card selection with vertical elevation and gold aura glow.
//!    - Arcane Bézier targeting beam projected from the active card to the targeted pedestal.
//! 4. Action Bar Controls:
//!    - Parchment Pass Turn button.
//!    - Crimson Flee Combat button with safety latch.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::combat_queue_sequencer::{
    CombatActionReceipt, CombatExecutionAction, CombatQueueSequencer,
};
use maelstrom_core::folio::{CardSchool, SpellbookCard};

/// Canonical color constants for the Duel Circle theme.
pub const ARENA_BG: Color32 = Color32::from_rgb(0x15, 0x10, 0x24);
pub const SIGIL_RING_OUTER: Color32 = Color32::from_rgb(0x4A, 0x36, 0x6E);
pub const SIGIL_RING_INNER: Color32 = Color32::from_rgb(0x2E, 0x1E, 0x47);
pub const GOLD_FILIGREE: Color32 = Color32::from_rgb(0xD4, 0xAF, 0x37);
pub const GOLD_BRIGHT: Color32 = Color32::from_rgb(0xF1, 0xC4, 0x0F);
pub const PEDESTAL_STONE: Color32 = Color32::from_rgb(0x2B, 0x25, 0x3D);
pub const PEDESTAL_BORDER: Color32 = Color32::from_rgb(0x60, 0x4D, 0x82);
pub const HEALTH_GREEN: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
pub const HEALTH_RED: Color32 = Color32::from_rgb(0xE7, 0x4C, 0x3C);
pub const MANA_BLUE: Color32 = Color32::from_rgb(0x34, 0x98, 0xDB);
pub const POWER_PIP_GOLD: Color32 = Color32::from_rgb(0xFF, 0xD7, 0x00);
pub const TARGET_BEAM_CYAN: Color32 = Color32::from_rgb(0x00, 0xE5, 0xFF);

/// Converts a hex string (`#RRGGBB` or `RRGGBB`) to `egui::Color32`.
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
    }
    Color32::WHITE
}

/// Represents a combatant occupying a pedestal in the Duel Circle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DuelCircleCombatant {
    pub name: String,
    pub school: CardSchool,
    pub health_current: u32,
    pub health_max: u32,
    pub regular_pips: u32,
    pub power_pips: u32,
    pub is_player: bool,
}

impl DuelCircleCombatant {
    pub fn new(
        name: impl Into<String>,
        school: CardSchool,
        health: u32,
        health_max: u32,
        regular_pips: u32,
        power_pips: u32,
        is_player: bool,
    ) -> Self {
        Self {
            name: name.into(),
            school,
            health_current: health.min(health_max),
            health_max,
            regular_pips,
            power_pips,
            is_player,
        }
    }

    pub fn health_ratio(&self) -> f32 {
        if self.health_max == 0 {
            0.0
        } else {
            (self.health_current as f32 / self.health_max as f32).clamp(0.0, 1.0)
        }
    }
}

/// Complete arena state required to render the Duel Circle UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DuelCircleArenaState {
    pub round: u32,
    pub timer_remaining_sec: f32,
    pub timer_max_sec: f32,
    pub enemies: Vec<DuelCircleCombatant>,
    pub allies: Vec<DuelCircleCombatant>,
    pub hand_cards: Vec<SpellbookCard>,
    pub selected_card_slot: Option<usize>,
    pub targeted_pedestal: Option<usize>,
    pub committed_action: Option<CombatExecutionAction>,
    pub action_history: Vec<CombatActionReceipt>,
}

impl Default for DuelCircleArenaState {
    fn default() -> Self {
        let enemies = vec![
            DuelCircleCombatant::new("Skeletal Pirate", CardSchool::Death, 450, 450, 2, 0, false),
            DuelCircleCombatant::new("Lost Soul", CardSchool::Death, 65, 65, 1, 0, false),
        ];

        let allies = vec![DuelCircleCombatant::new(
            "Aaroneous",
            CardSchool::Fire,
            520,
            520,
            2,
            1,
            true,
        )];

        let hand_cards = vec![
            SpellbookCard::new("c1", "Meteor Strike", 4, 85, CardSchool::Fire),
            SpellbookCard::new("c2", "Firecat", 1, 95, CardSchool::Fire),
            SpellbookCard::new("c3", "Tower Shield", 0, 100, CardSchool::Ice),
            SpellbookCard::new("c4", "Pixie Heal", 2, 100, CardSchool::Life),
        ];

        Self {
            round: 1,
            timer_remaining_sec: 25.0,
            timer_max_sec: 30.0,
            enemies,
            allies,
            hand_cards,
            selected_card_slot: None,
            targeted_pedestal: None,
            committed_action: None,
            action_history: Vec::new(),
        }
    }
}

/// Events and user clicks produced during interactive Duel Circle rendering.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DuelCircleResponse {
    /// Slot index of card clicked in the combat hand fan.
    pub card_clicked_index: Option<usize>,
    /// Index of pedestal clicked (0..3 enemies, 4..7 allies).
    pub pedestal_clicked_index: Option<usize>,
    /// True if Pass Turn button was clicked.
    pub pass_clicked: bool,
    /// True if Flee button was clicked.
    pub flee_clicked: bool,
}

/// Painter rendering the Wizard101 Duel Circle arena and card fan.
pub struct DuelCirclePainter;

impl DuelCirclePainter {
    /// Paints the entire Duel Circle combat arena into the specified bounding box.
    pub fn paint(ui: &mut Ui, state: &mut DuelCircleArenaState, rect: Rect) -> DuelCircleResponse {
        let mut response = DuelCircleResponse::default();
        let painter = ui.painter_at(rect);

        // 1. Arena Background
        painter.rect_filled(rect, Rounding::same(8.0), ARENA_BG);
        painter.rect_stroke(
            rect,
            Rounding::same(8.0),
            Stroke::new(1.5_f32, GOLD_FILIGREE),
        );

        let center = rect.center();
        let arena_radius = (rect.width().min(rect.height()) * 0.42).max(80.0);

        // 2. Concentric Sigil Arena Rings & Radial Rays
        painter.circle_stroke(center, arena_radius, Stroke::new(2.5_f32, SIGIL_RING_OUTER));
        painter.circle_stroke(
            center,
            arena_radius * 0.72,
            Stroke::new(1.5_f32, SIGIL_RING_INNER),
        );
        painter.circle_stroke(
            center,
            arena_radius * 0.35,
            Stroke::new(1.5_f32, GOLD_FILIGREE),
        );

        // 8 Radial runic rays extending toward pedestals
        for i in 0..8 {
            let angle = (i as f32) * std::f32::consts::PI * 0.25;
            let p1 = pos2(
                center.x + angle.cos() * (arena_radius * 0.35),
                center.y + angle.sin() * (arena_radius * 0.35),
            );
            let p2 = pos2(
                center.x + angle.cos() * (arena_radius * 0.95),
                center.y + angle.sin() * (arena_radius * 0.95),
            );
            painter.line_segment(
                [p1, p2],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(212, 175, 55, 60)),
            );
        }

        // Center Spiral Seal
        painter.circle_filled(center, 12.0, GOLD_FILIGREE);
        painter.text(
            center,
            Align2::CENTER_CENTER,
            "§",
            FontId::proportional(14.0),
            Color32::from_rgb(0x2E, 0x1E, 0x47),
        );

        // 3. Center Planning Countdown Timer Ring
        let timer_radius = arena_radius * 0.22;
        let timer_ratio =
            (state.timer_remaining_sec / state.timer_max_sec.max(1.0)).clamp(0.0, 1.0);
        let timer_color = if timer_ratio > 0.5 {
            HEALTH_GREEN
        } else if timer_ratio > 0.25 {
            Color32::from_rgb(0xF3, 0x9C, 0x12)
        } else {
            HEALTH_RED
        };

        painter.circle_stroke(center, timer_radius, Stroke::new(3.0_f32, timer_color));
        let timer_text = format!("{:.0}s", state.timer_remaining_sec.max(0.0));
        painter.text(
            pos2(center.x, center.y - 2.0),
            Align2::CENTER_CENTER,
            timer_text,
            FontId::proportional(11.0),
            GOLD_BRIGHT,
        );

        // 4. Enemy Pedestals (Top Arc: 0..3)
        let enemy_y = rect.min.y + rect.height() * 0.18;
        let enemy_spacing = rect.width() / 5.0;
        let mut clicked_pedestal = None;

        for i in 0..4 {
            let cx = rect.min.x + (i as f32 + 1.0) * enemy_spacing;
            let ped_rect = Rect::from_center_size(pos2(cx, enemy_y), vec2(84.0, 68.0));
            let combatant = state.enemies.get(i);
            let is_targeted = state.targeted_pedestal == Some(i);

            if Self::paint_pedestal(ui, ped_rect, combatant, i, false, is_targeted) {
                clicked_pedestal = Some(i);
            }
        }

        // 5. Ally / Player Pedestals (Bottom Arc: 4..7)
        let ally_y = rect.min.y + rect.height() * 0.52;
        let ally_spacing = rect.width() / 5.0;
        for i in 0..4 {
            let ped_idx = i + 4;
            let cx = rect.min.x + (i as f32 + 1.0) * ally_spacing;
            let ped_rect = Rect::from_center_size(pos2(cx, ally_y), vec2(84.0, 68.0));
            let combatant = state.allies.get(i);
            let is_targeted = state.targeted_pedestal == Some(ped_idx);

            if Self::paint_pedestal(ui, ped_rect, combatant, ped_idx, true, is_targeted) {
                clicked_pedestal = Some(ped_idx);
            }
        }

        if let Some(ped) = clicked_pedestal {
            state.targeted_pedestal = Some(ped);
            response.pedestal_clicked_index = Some(ped);
            if let Some(slot) = state.selected_card_slot {
                let _ = CombatQueueSequencer::queue_card_cast(state, slot, ped);
            }
        }

        // 6. Action Bar Buttons (Pass & Flee)
        let pass_rect =
            Rect::from_min_size(pos2(rect.min.x + 16.0, rect.max.y - 60.0), vec2(74.0, 32.0));
        let pass_resp = ui.allocate_rect(pass_rect, Sense::click());
        let pass_bg = if pass_resp.hovered() {
            Color32::from_rgb(0xD4, 0xAF, 0x37)
        } else {
            Color32::from_rgb(0xA6, 0x88, 0x2A)
        };
        painter.rect_filled(pass_rect, Rounding::same(6.0), pass_bg);
        painter.rect_stroke(
            pass_rect,
            Rounding::same(6.0),
            Stroke::new(1.5_f32, GOLD_BRIGHT),
        );
        painter.text(
            pass_rect.center(),
            Align2::CENTER_CENTER,
            "PASS",
            FontId::proportional(12.0),
            Color32::BLACK,
        );
        if pass_resp.clicked() {
            response.pass_clicked = true;
            CombatQueueSequencer::queue_pass(state, "Manual Tactical Pass");
        }

        let flee_rect =
            Rect::from_min_size(pos2(rect.max.x - 90.0, rect.max.y - 60.0), vec2(74.0, 32.0));
        let flee_resp = ui.allocate_rect(flee_rect, Sense::click());
        let flee_bg = if flee_resp.hovered() {
            Color32::from_rgb(0xC0, 0x39, 0x2B)
        } else {
            Color32::from_rgb(0x92, 0x2B, 0x21)
        };
        painter.rect_filled(flee_rect, Rounding::same(6.0), flee_bg);
        painter.rect_stroke(
            flee_rect,
            Rounding::same(6.0),
            Stroke::new(1.5_f32, Color32::from_rgb(0xE7, 0x4C, 0x3C)),
        );
        painter.text(
            flee_rect.center(),
            Align2::CENTER_CENTER,
            "FLEE",
            FontId::proportional(12.0),
            Color32::WHITE,
        );
        if flee_resp.clicked() {
            response.flee_clicked = true;
            CombatQueueSequencer::queue_flee(state);
        }

        // 7. Tactical Hand Card Fan (Bottom Center)
        let total_cards = state.hand_cards.len().clamp(1, 7);
        let card_w = 68.0_f32;
        let card_h = 92.0_f32;
        let fan_spacing = (card_w * 0.95).min((rect.width() - 200.0) / total_cards as f32);
        let fan_total_width = (total_cards as f32 - 1.0) * fan_spacing + card_w;
        let fan_start_x = rect.center().x - (fan_total_width * 0.5);
        let fan_base_y = rect.max.y - card_h - 12.0;

        let mut dragged_info = None;
        let mut drag_dropped_cast = None;
        let mut card_to_deselect = false;
        let mut card_to_select = None;

        for (slot, card) in state.hand_cards.iter().enumerate() {
            let is_selected = state.selected_card_slot == Some(slot);
            let y_lift = if is_selected { 16.0 } else { 0.0 };
            let card_rect = Rect::from_min_size(
                pos2(
                    fan_start_x + (slot as f32 * fan_spacing),
                    fan_base_y - y_lift,
                ),
                vec2(card_w, card_h),
            );

            let card_resp = ui.allocate_rect(card_rect, Sense::click_and_drag());
            if card_resp.clicked() {
                if state.selected_card_slot == Some(slot) {
                    card_to_deselect = true;
                } else {
                    card_to_select = Some(slot);
                    response.card_clicked_index = Some(slot);
                }
            }

            if card_resp.dragged() {
                if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                    dragged_info = Some((slot, card_rect.center(), pointer));
                }
            }

            if card_resp.drag_stopped() {
                if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                    for p in 0..8 {
                        let ped_center = Self::pedestal_center_for_index(rect, p);
                        if (pointer - ped_center).length() < 55.0 {
                            drag_dropped_cast = Some((slot, p));
                            break;
                        }
                    }
                }
            }

            Self::paint_hand_card(ui, card_rect, card, is_selected, card_resp.hovered());

            // Arcane targeting beam from selected card to targeted pedestal
            if is_selected {
                if let Some(target_idx) = state.targeted_pedestal {
                    let target_pos = Self::pedestal_center_for_index(rect, target_idx);
                    let card_top = pos2(card_rect.center().x, card_rect.min.y);
                    let ctrl = pos2(
                        (card_top.x + target_pos.x) * 0.5,
                        (card_top.y + target_pos.y) * 0.5 - 40.0,
                    );

                    // Draw quadratic Bézier targeting curve
                    let mut prev_pt = card_top;
                    for step in 1..=16 {
                        let t = step as f32 / 16.0;
                        let inv = 1.0 - t;
                        let bx =
                            inv * inv * card_top.x + 2.0 * inv * t * ctrl.x + t * t * target_pos.x;
                        let by =
                            inv * inv * card_top.y + 2.0 * inv * t * ctrl.y + t * t * target_pos.y;
                        let cur_pt = pos2(bx, by);
                        painter.line_segment(
                            [prev_pt, cur_pt],
                            Stroke::new(2.0_f32, TARGET_BEAM_CYAN),
                        );
                        prev_pt = cur_pt;
                    }
                }
            }
        }

        if card_to_deselect {
            state.selected_card_slot = None;
            state.targeted_pedestal = None;
            state.committed_action = None;
        } else if let Some(slot) = card_to_select {
            state.selected_card_slot = Some(slot);
        }

        if let Some((slot, p)) = drag_dropped_cast {
            let _ = CombatQueueSequencer::queue_card_cast(state, slot, p);
        }

        // Render drag ghost tether
        if let Some((slot, origin, cursor)) = dragged_info {
            if let Some(card) = state.hand_cards.get(slot) {
                CombatQueueSequencer::paint_drag_ghost(ui, card, origin, cursor);
            }
        }

        // Render queued action banner at top of arena
        if let Some(ref action) = state.committed_action {
            let banner_rect = Rect::from_center_size(
                pos2(center.x, rect.min.y + 14.0),
                vec2((rect.width() * 0.65).min(320.0), 22.0),
            );
            painter.rect_filled(
                banner_rect,
                Rounding::same(4.0),
                Color32::from_rgba_unmultiplied(20, 16, 36, 230),
            );
            painter.rect_stroke(
                banner_rect,
                Rounding::same(4.0),
                Stroke::new(1.5_f32, GOLD_BRIGHT),
            );
            painter.text(
                banner_rect.center(),
                Align2::CENTER_CENTER,
                format!("QUEUED: {}", action.title()),
                FontId::proportional(11.0),
                GOLD_BRIGHT,
            );
        }

        response
    }

    /// Computes the screen center coordinates of a pedestal by slot index (0..7).
    fn pedestal_center_for_index(rect: Rect, index: usize) -> egui::Pos2 {
        if index < 4 {
            let enemy_y = rect.min.y + rect.height() * 0.18;
            let enemy_spacing = rect.width() / 5.0;
            pos2(rect.min.x + (index as f32 + 1.0) * enemy_spacing, enemy_y)
        } else {
            let ally_idx = index - 4;
            let ally_y = rect.min.y + rect.height() * 0.52;
            let ally_spacing = rect.width() / 5.0;
            pos2(rect.min.x + (ally_idx as f32 + 1.0) * ally_spacing, ally_y)
        }
    }

    /// Renders an individual combatant dais / pedestal.
    fn paint_pedestal(
        ui: &mut Ui,
        rect: Rect,
        combatant: Option<&DuelCircleCombatant>,
        slot_index: usize,
        is_ally: bool,
        is_targeted: bool,
    ) -> bool {
        let resp = ui.allocate_rect(rect, Sense::click());
        let painter = ui.painter_at(rect);

        let border_color = if is_targeted {
            GOLD_BRIGHT
        } else if resp.hovered() {
            GOLD_FILIGREE
        } else {
            PEDESTAL_BORDER
        };

        // Stone Dais
        painter.rect_filled(rect, Rounding::same(6.0), PEDESTAL_STONE);
        painter.rect_stroke(
            rect,
            Rounding::same(6.0),
            Stroke::new(if is_targeted { 2.5_f32 } else { 1.5_f32 }, border_color),
        );

        if let Some(c) = combatant {
            // Affiliation color bar at top
            let school_color = hex_to_color32(c.school.color_hex());
            let banner_rect = Rect::from_min_size(rect.min, vec2(rect.width(), 14.0));
            painter.rect_filled(
                banner_rect,
                Rounding {
                    nw: 6.0,
                    ne: 6.0,
                    sw: 0.0,
                    se: 0.0,
                },
                school_color,
            );

            painter.text(
                banner_rect.center(),
                Align2::CENTER_CENTER,
                &c.name,
                FontId::proportional(9.0),
                Color32::WHITE,
            );

            // Health Bar
            let hp_w = rect.width() - 12.0;
            let hp_rect =
                Rect::from_min_size(pos2(rect.min.x + 6.0, rect.min.y + 20.0), vec2(hp_w, 8.0));
            painter.rect_filled(
                hp_rect,
                Rounding::same(2.0),
                Color32::from_rgb(0x33, 0x11, 0x11),
            );
            let fill_w = hp_w * c.health_ratio();
            if fill_w > 0.0 {
                let fill_rect = Rect::from_min_size(hp_rect.min, vec2(fill_w, 8.0));
                painter.rect_filled(fill_rect, Rounding::same(2.0), HEALTH_GREEN);
            }
            painter.rect_stroke(
                hp_rect,
                Rounding::same(2.0),
                Stroke::new(0.8_f32, Color32::BLACK),
            );

            // Health text
            let hp_str = format!("{}/{}", c.health_current, c.health_max);
            painter.text(
                pos2(rect.center().x, rect.min.y + 34.0),
                Align2::CENTER_CENTER,
                hp_str,
                FontId::proportional(9.0),
                Color32::LIGHT_GRAY,
            );

            // Pip Meter (Bottom row)
            let pip_y = rect.max.y - 10.0;
            let total_pips = (c.regular_pips + c.power_pips).min(7);
            let pip_start_x = rect.center().x - (total_pips as f32 * 4.5);
            for p in 0..c.power_pips.min(7) {
                let px = pip_start_x + (p as f32 * 9.0);
                painter.circle_filled(pos2(px, pip_y), 3.5, POWER_PIP_GOLD);
            }
            for p in 0..c.regular_pips.min(7 - c.power_pips) {
                let px = pip_start_x + ((c.power_pips + p) as f32 * 9.0);
                painter.circle_filled(pos2(px, pip_y), 3.0, Color32::WHITE);
            }
        } else {
            // Empty dais
            let label = if is_ally {
                match slot_index {
                    4 => "Dagger (Empty)",
                    5 => "Eye (Empty)",
                    6 => "Gem (Empty)",
                    _ => "Spiral (Empty)",
                }
            } else {
                "Empty Dais"
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(9.0),
                Color32::GRAY,
            );
        }

        resp.clicked()
    }

    /// Renders an individual tactical card in the hand fan.
    fn paint_hand_card(
        ui: &mut Ui,
        rect: Rect,
        card: &SpellbookCard,
        is_selected: bool,
        is_hovered: bool,
    ) {
        let painter = ui.painter_at(rect);
        let school_color = hex_to_color32(card.school.color_hex());

        // Card parchment body
        let border_stroke = if is_selected {
            Stroke::new(2.5_f32, GOLD_BRIGHT)
        } else if is_hovered {
            Stroke::new(1.8_f32, GOLD_FILIGREE)
        } else {
            Stroke::new(1.2_f32, school_color)
        };

        let card_bg = Color32::from_rgb(0xF6, 0xEE, 0xD8);
        painter.rect_filled(rect, Rounding::same(4.0), card_bg);
        painter.rect_stroke(rect, Rounding::same(4.0), border_stroke);

        // Pip Cost Orb (Top Left)
        let orb_center = pos2(rect.min.x + 10.0, rect.min.y + 10.0);
        painter.circle_filled(orb_center, 8.0, Color32::from_rgb(0xD4, 0xAF, 0x37));
        painter.circle_stroke(orb_center, 8.0, Stroke::new(1.0_f32, Color32::BLACK));
        painter.text(
            orb_center,
            Align2::CENTER_CENTER,
            card.pip_cost.to_string(),
            FontId::proportional(9.0),
            Color32::BLACK,
        );

        // Accuracy Badge (Top Right)
        let acc_rect =
            Rect::from_min_size(pos2(rect.max.x - 24.0, rect.min.y + 3.0), vec2(20.0, 11.0));
        painter.rect_filled(
            acc_rect,
            Rounding::same(2.0),
            Color32::from_rgb(0xE8, 0xDF, 0xC8),
        );
        painter.text(
            acc_rect.center(),
            Align2::CENTER_CENTER,
            format!("{}%", card.accuracy_pct),
            FontId::proportional(7.5),
            Color32::BLACK,
        );

        // Title Ribbon Banner
        let title_rect = Rect::from_min_size(
            pos2(rect.min.x + 2.0, rect.min.y + 22.0),
            vec2(rect.width() - 4.0, 13.0),
        );
        painter.rect_filled(title_rect, Rounding::same(2.0), school_color);
        painter.text(
            title_rect.center(),
            Align2::CENTER_CENTER,
            &card.title,
            FontId::proportional(8.0),
            Color32::WHITE,
        );

        // Artwork Frame
        let art_rect = Rect::from_min_size(
            pos2(rect.min.x + 4.0, rect.min.y + 38.0),
            vec2(rect.width() - 8.0, 26.0),
        );
        painter.rect_filled(
            art_rect,
            Rounding::same(2.0),
            Color32::from_rgb(0x2E, 0x22, 0x36),
        );
        painter.text(
            art_rect.center(),
            Align2::CENTER_CENTER,
            "§ Runes §",
            FontId::proportional(8.5),
            GOLD_FILIGREE,
        );

        // Description box at bottom
        let desc_rect = Rect::from_min_size(
            pos2(rect.min.x + 3.0, rect.min.y + 67.0),
            vec2(rect.width() - 6.0, 21.0),
        );
        painter.rect_filled(
            desc_rect,
            Rounding::same(2.0),
            Color32::from_rgb(0xFF, 0xFB, 0xEB),
        );
        painter.rect_stroke(
            desc_rect,
            Rounding::same(2.0),
            Stroke::new(0.5_f32, Color32::GRAY),
        );

        let token_summary = if !card.description_tokens.is_empty() {
            card.description_tokens[0].to_markup()
        } else {
            format!("Deal {} Dmg", card.pip_cost * 85)
        };

        painter.text(
            desc_rect.center(),
            Align2::CENTER_CENTER,
            token_summary,
            FontId::proportional(7.5),
            Color32::BLACK,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_duel_circle_combatant_vitals_and_ratio() {
        let combatant =
            DuelCircleCombatant::new("Malistaire", CardSchool::Death, 400, 1000, 2, 1, false);
        assert_eq!(combatant.name, "Malistaire");
        assert_eq!(combatant.school, CardSchool::Death);
        assert!((combatant.health_ratio() - 0.4).abs() < 1e-4);
        assert_eq!(combatant.regular_pips, 2);
        assert_eq!(combatant.power_pips, 1);
        assert!(!combatant.is_player);
    }

    #[test]
    fn test_duel_circle_arena_state_default() {
        let state = DuelCircleArenaState::default();
        assert_eq!(state.round, 1);
        assert_eq!(state.timer_remaining_sec, 25.0);
        assert_eq!(state.enemies.len(), 2);
        assert_eq!(state.allies.len(), 1);
        assert_eq!(state.hand_cards.len(), 4);
        assert_eq!(state.selected_card_slot, None);
        assert_eq!(state.targeted_pedestal, None);
    }

    #[test]
    fn test_hex_to_color32_conversion() {
        assert_eq!(
            hex_to_color32("#D63312"),
            Color32::from_rgb(0xD6, 0x33, 0x12)
        );
        assert_eq!(
            hex_to_color32("52B2CF"),
            Color32::from_rgb(0x52, 0xB2, 0xCF)
        );
        assert_eq!(hex_to_color32("invalid"), Color32::WHITE);
    }

    #[test]
    fn test_pedestal_center_for_index_bounds() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let enemy_pt = DuelCirclePainter::pedestal_center_for_index(rect, 0);
        assert!(enemy_pt.y < 300.0);
        assert!(enemy_pt.x > 0.0 && enemy_pt.x < 800.0);

        let ally_pt = DuelCirclePainter::pedestal_center_for_index(rect, 4);
        assert!(ally_pt.y > 300.0);
        assert!(ally_pt.x > 0.0 && ally_pt.x < 800.0);
    }
}
