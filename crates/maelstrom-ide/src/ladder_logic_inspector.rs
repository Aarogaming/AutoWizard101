//! `ladder_logic_inspector`: Studio 5000 / Rockwell-style Ladder Logic Inspector & Live Simulator for `maelstrom-ide`.
//!
//! Provides a complete, interactive IDE component for inspecting, authoring, and simulating
//! the Studio 5000-esque ladder logic program situated on the reverse side of W101 Spellbook cards:
//! 1. Interactive Schematic Blueprint:
//!    - Left Power Rail (L1 24VDC, emerald green `#2ECC71`).
//!    - Right Return Rail (L2 COM, neutral slate `#95A5A6`).
//!    - Horizontal rung wires with real-time electrical continuity highlighting.
//!    - Contact symbols: `XIC` `-[ ]-`, `XIO` `-[/]-`, and `Compare` `-[CMP]-`.
//!    - Coil symbols: `OTE` `-( )-`, `OTL` `-(L)-`, `OTU` `-(U)-`, and `TON` `-[TON]-`.
//!    - Interactive element selection (clicking a rung, contact, or coil highlights it for tuning).
//! 2. Rung & Instruction Editor:
//!    - Append new rungs, move rungs up/down, delete rungs, and edit rung comments.
//!    - Insert input contacts (`XIC`, `XIO`, `Compare`) with tag binding, operator, and threshold.
//!    - Insert output coils (`OTE`, `OTL`, `OTU`, `TON`) with target tags and timer presets.
//!    - Delete selected instructions.
//! 3. Tag Simulation Bench & Live Force Panel:
//!    - Standard PLC partition tags (`SYS.*`, `NAV.*`, `COMBAT.*`, `CMD.*`, `LATCH.*`, `T4:*`).
//!    - Live value inspection, 0/1 bit toggling, and analog DragValue adjustment.
//!    - Single-cycle PLC scan execution (`card.scan_ladder_logic`) and continuous auto-scan mode.
//! 4. TOML Export & Import:
//!    - Roundtrip serialization and deserialization of card ladder rungs for persistence.

use std::collections::BTreeMap;

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

use maelstrom_core::folio::{
    CompareOp, LadderCoil, LadderContact, LadderRung, RungEvaluationResult, SpellbookCard,
};
use maelstrom_core::plc_watchdog_supervisor::{dry_run_rungs_against_tags, PlcScanDryRunReport};

/// Blueprint theme color palette.
pub const BLUEPRINT_BG: Color32 = Color32::from_rgb(0x10, 0x1E, 0x2E);
pub const BLUEPRINT_GRID: Color32 = Color32::from_rgb(0x18, 0x2A, 0x3E);
pub const POWER_RAIL_LEFT: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
pub const RETURN_RAIL_RIGHT: Color32 = Color32::from_rgb(0x95, 0xA5, 0xA6);
pub const RUNG_WIRE_INACTIVE: Color32 = Color32::from_rgb(0x34, 0x98, 0xDB);
pub const ENERGIZED_GREEN: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
pub const DE_ENERGIZED_RED: Color32 = Color32::from_rgb(0xE7, 0x4C, 0x3C);
pub const GOLD_ACCENT: Color32 = Color32::from_rgb(0xD4, 0xAF, 0x37);
pub const SELECTION_AURA: Color32 = Color32::from_rgb(0xF1, 0xC4, 0x0F);
pub const CONTACT_FILL: Color32 = Color32::from_rgb(0x1A, 0x2C, 0x42);
pub const COIL_FILL: Color32 = Color32::from_rgb(0x1A, 0x2C, 0x42);

/// Identifies an individually selected instruction within a rung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstructionSelection {
    Contact {
        rung_index: usize,
        contact_index: usize,
    },
    Coil {
        rung_index: usize,
        coil_index: usize,
    },
}

/// Selector choice for inserting new contacts in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContactKindChoice {
    Xic,
    Xio,
    Compare,
}

impl ContactKindChoice {
    pub const ALL: [Self; 3] = [Self::Xic, Self::Xio, Self::Compare];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Xic => "XIC - Examine If Closed -[ ]-",
            Self::Xio => "XIO - Examine If Open -[/]-",
            Self::Compare => "CMP - Value Compare -[CMP]-",
        }
    }
}

/// Selector choice for inserting new coils in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoilKindChoice {
    Ote,
    Otl,
    Otu,
    Ton,
}

impl CoilKindChoice {
    pub const ALL: [Self; 4] = [Self::Ote, Self::Otl, Self::Otu, Self::Ton];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Ote => "OTE - Output Energize -( )-",
            Self::Otl => "OTL - Output Latch -(L)-",
            Self::Otu => "OTU - Output Unlatch -(U)-",
            Self::Ton => "TON - Timer On-Delay -[TON]-",
        }
    }
}

/// State tracking configuration and simulation memory for the Ladder Logic Inspector.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LadderLogicInspectorState {
    /// Simulated tag memory database.
    pub simulated_tags: BTreeMap<String, f64>,
    /// Currently selected rung index.
    pub selected_rung_index: Option<usize>,
    /// Currently selected contact or coil instruction.
    pub selected_instruction: Option<InstructionSelection>,
    /// Results of the most recent PLC scan cycle.
    pub last_scan_results: Vec<RungEvaluationResult>,
    /// Blocked-contact and 3-phase committed coil-delta diagnostics (`PROP-PLC-01`).
    pub last_dry_run_report: Option<PlcScanDryRunReport>,
    /// Whether continuous auto-scan is active on every UI frame.
    pub auto_scan: bool,
    /// Scratch comment for appending a new rung.
    pub new_rung_comment: String,
    /// Scratch tag name for inserting a new contact.
    pub new_contact_tag: String,
    /// Scratch contact type choice.
    pub new_contact_kind: ContactKindChoice,
    /// Scratch comparison operator.
    pub new_compare_op: CompareOp,
    /// Scratch comparison threshold.
    pub new_compare_threshold: f64,
    /// Scratch tag name for inserting a new coil.
    pub new_coil_tag: String,
    /// Scratch coil type choice.
    pub new_coil_kind: CoilKindChoice,
    /// Scratch TON timer preset duration in milliseconds.
    pub new_ton_preset_ms: f64,
    /// Scratch tag name for adding a custom simulated tag.
    pub new_custom_tag_name: String,
    /// Scratch tag value for adding a custom simulated tag.
    pub new_custom_tag_value: f64,
    /// Scratch TOML buffer for export/import operations.
    pub toml_buffer: String,
    /// Notification banner message and severity (`is_error`).
    pub status_message: Option<(String, bool)>,
}

impl Default for LadderLogicInspectorState {
    fn default() -> Self {
        let mut simulated_tags = BTreeMap::new();
        // Standard supervisory & platform tags
        simulated_tags.insert("target.foreground".into(), 1.0);
        simulated_tags.insert("supervisor.paused".into(), 0.0);
        // System vitals and status
        simulated_tags.insert("SYS.IN_COMBAT".into(), 0.0);
        simulated_tags.insert("SYS.TARGET_HEALTH".into(), 1.0);
        simulated_tags.insert("SYS.HEALTH_PCT".into(), 0.85);
        simulated_tags.insert("SYS.MANA_PCT".into(), 0.60);
        // Navigation telemetry
        simulated_tags.insert("NAV.WAYPOINT_DIST".into(), 45.0);
        simulated_tags.insert("NAV.HEADING_ERR".into(), 2.5);
        simulated_tags.insert("NAV.PATH_OBSTRUCTED".into(), 0.0);
        // Combat state
        simulated_tags.insert("COMBAT.PIPS".into(), 4.0);
        simulated_tags.insert("COMBAT.POWER_PIPS".into(), 2.0);
        simulated_tags.insert("COMBAT.ROUND".into(), 1.0);
        // Command latches
        simulated_tags.insert("LATCH.EMERGENCY_FLEE".into(), 0.0);
        simulated_tags.insert("LATCH.SUPERVISOR_HOLD".into(), 0.0);
        // Timer tag defaults
        simulated_tags.insert("T4:0.PRE".into(), 2000.0);
        simulated_tags.insert("T4:0.ACC".into(), 0.0);
        simulated_tags.insert("T4:0.DN".into(), 0.0);

        Self {
            simulated_tags,
            selected_rung_index: Some(0),
            selected_instruction: None,
            last_scan_results: Vec::new(),
            last_dry_run_report: None,
            auto_scan: false,
            new_rung_comment: "Tactical Execution Condition".into(),
            new_contact_tag: "target.foreground".into(),
            new_contact_kind: ContactKindChoice::Xic,
            new_compare_op: CompareOp::Greater,
            new_compare_threshold: 0.0,
            new_coil_tag: "CMD.EXECUTE".into(),
            new_coil_kind: CoilKindChoice::Ote,
            new_ton_preset_ms: 1000.0,
            new_custom_tag_name: "SYS.CUSTOM_FLAG".into(),
            new_custom_tag_value: 1.0,
            toml_buffer: String::new(),
            status_message: None,
        }
    }
}

/// Studio 5000 Ladder Logic Inspector & Live Simulator widget controller.
pub struct LadderLogicInspector;

impl LadderLogicInspector {
    /// Runs a 3-phase PLC dry-run against `state.simulated_tags`, storing blocked contacts and
    /// committed coil deltas in `state.last_dry_run_report` before updating `state.simulated_tags`.
    pub fn evaluate_dry_run_diagnostics(
        state: &mut LadderLogicInspectorState,
        card: &SpellbookCard,
        delta_time_ms: f64,
    ) -> PlcScanDryRunReport {
        let report =
            dry_run_rungs_against_tags(&card.ladder_rungs, &state.simulated_tags, delta_time_ms);
        state.last_scan_results = report.rung_results.clone();
        for (k, v) in &report.committed_coil_deltas {
            state.simulated_tags.insert(k.clone(), *v);
        }
        state.last_dry_run_report = Some(report.clone());
        report
    }

    /// Renders the complete Ladder Logic Inspector UI inside an existing `egui::Ui`.
    pub fn ui(ui: &mut Ui, state: &mut LadderLogicInspectorState, card: &mut SpellbookCard) {
        // Run auto-scan cycle if enabled
        if state.auto_scan {
            let _ = Self::evaluate_dry_run_diagnostics(state, card, 50.0);
        }

        // Notification status banner
        if let Some((msg, is_error)) = &state.status_message {
            let color = if *is_error {
                DE_ENERGIZED_RED
            } else {
                ENERGIZED_GREEN
            };
            ui.colored_label(color, format!("● {msg}"));
            ui.separator();
        }

        ui.horizontal(|ui| {
            ui.heading(format!("Ladder Logic: {}", card.title));
            ui.label(format!("({} Rungs)", card.ladder_rungs.len()));
        });
        ui.separator();

        // 1. Interactive Schematic Blueprint View
        let schematic_height = (card.ladder_rungs.len() as f32 * 85.0 + 50.0).max(180.0);
        let avail_w = ui.available_width().max(300.0);
        let (rect, _response) =
            ui.allocate_exact_size(vec2(avail_w, schematic_height), Sense::click());
        Self::paint_schematic(ui, state, card, rect);

        ui.add_space(8.0);
        ui.separator();

        // 2. Tabbed sub-panels: [Rung Editor] [Tag Simulator Bench] [TOML I/O]
        egui::CollapsingHeader::new("Rung & Instruction Authoring")
            .default_open(true)
            .show(ui, |ui| {
                Self::render_rung_editor(ui, state, card);
            });

        ui.separator();

        egui::CollapsingHeader::new("Live Tag Simulator & Force Bench")
            .default_open(true)
            .show(ui, |ui| {
                Self::render_tag_simulation_bench(ui, state, card);
            });

        ui.separator();

        egui::CollapsingHeader::new("TOML Import / Export")
            .default_open(false)
            .show(ui, |ui| {
                Self::render_toml_io(ui, state, card);
            });
    }

    /// Paints the Studio 5000 blueprint schematic on an allocated rectangle.
    pub fn paint_schematic(
        ui: &mut Ui,
        state: &mut LadderLogicInspectorState,
        card: &mut SpellbookCard,
        rect: Rect,
    ) {
        let painter = ui.painter_at(rect);

        // Dark Blueprint background
        painter.rect_filled(rect, Rounding::same(4.0), BLUEPRINT_BG);
        painter.rect_stroke(
            rect,
            Rounding::same(4.0),
            Stroke::new(1.5_f32, BLUEPRINT_GRID),
        );

        let rail_left_x = rect.min.x + 35.0;
        let rail_right_x = rect.max.x - 35.0;
        let content_top_y = rect.min.y + 24.0;
        let content_bot_y = rect.max.y - 10.0;

        // Left Power Rail L1 (24VDC Emerald)
        painter.line_segment(
            [
                pos2(rail_left_x, content_top_y),
                pos2(rail_left_x, content_bot_y),
            ],
            Stroke::new(3.5_f32, POWER_RAIL_LEFT),
        );
        painter.text(
            pos2(rail_left_x, rect.min.y + 12.0),
            Align2::CENTER_CENTER,
            "L1 (+24V)",
            FontId::proportional(11.0),
            POWER_RAIL_LEFT,
        );

        // Right Return Rail L2 (COM Slate)
        painter.line_segment(
            [
                pos2(rail_right_x, content_top_y),
                pos2(rail_right_x, content_bot_y),
            ],
            Stroke::new(3.5_f32, RETURN_RAIL_RIGHT),
        );
        painter.text(
            pos2(rail_right_x, rect.min.y + 12.0),
            Align2::CENTER_CENTER,
            "L2 (COM)",
            FontId::proportional(11.0),
            RETURN_RAIL_RIGHT,
        );

        if card.ladder_rungs.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No ladder rungs configured. Add a rung below.",
                FontId::proportional(13.0),
                Color32::GRAY,
            );
            return;
        }

        let rung_spacing = 80.0;
        let mut clicked_contact = None;
        let mut clicked_coil = None;
        let mut clicked_rung = None;

        let pointer_pos = ui.input(|i| i.pointer.interact_pos());
        let pointer_clicked = ui.input(|i| i.pointer.primary_clicked());

        for (rung_idx, rung) in card.ladder_rungs.iter().enumerate() {
            let rung_y = content_top_y + 25.0 + (rung_idx as f32 * rung_spacing);
            if rung_y > content_bot_y - 20.0 {
                break;
            }

            let is_selected_rung = state.selected_rung_index == Some(rung_idx);
            let is_energized = state
                .last_scan_results
                .get(rung_idx)
                .map_or(false, |r| r.energized);

            let wire_color = if is_energized {
                ENERGIZED_GREEN
            } else {
                RUNG_WIRE_INACTIVE
            };

            // Rung selection highlight box
            let rung_rect = Rect::from_min_max(
                pos2(rail_left_x - 5.0, rung_y - 28.0),
                pos2(rail_right_x + 5.0, rung_y + 40.0),
            );
            if is_selected_rung {
                painter.rect_filled(
                    rung_rect,
                    Rounding::same(3.0),
                    Color32::from_rgba_unmultiplied(241, 196, 15, 25),
                );
                painter.rect_stroke(
                    rung_rect,
                    Rounding::same(3.0),
                    Stroke::new(1.0_f32, SELECTION_AURA),
                );
            }

            // Check if user clicked the rung background
            if pointer_clicked {
                if let Some(pos) = pointer_pos {
                    if rung_rect.contains(pos) {
                        clicked_rung = Some(rung_idx);
                    }
                }
            }

            // Rung comment header
            painter.text(
                pos2(rail_left_x + 12.0, rung_y - 16.0),
                Align2::LEFT_CENTER,
                format!("Rung {}: {}", rung_idx, rung.comment),
                FontId::proportional(11.0),
                if is_selected_rung {
                    SELECTION_AURA
                } else {
                    GOLD_ACCENT
                },
            );

            // Horizontal power wire
            painter.line_segment(
                [pos2(rail_left_x, rung_y), pos2(rail_right_x, rung_y)],
                Stroke::new(1.8_f32, wire_color),
            );

            // Draw contacts along the left half of the rung
            let contact_start_x = rail_left_x + 40.0;
            let contact_spacing = 95.0;

            for (c_idx, contact) in rung.contacts.iter().enumerate() {
                let cx = contact_start_x + (c_idx as f32 * contact_spacing);
                if cx + 45.0 > rail_right_x - 120.0 {
                    break;
                }

                let contact_box = Rect::from_center_size(pos2(cx, rung_y), vec2(70.0, 32.0));
                let is_selected_contact = state.selected_instruction
                    == Some(InstructionSelection::Contact {
                        rung_index: rung_idx,
                        contact_index: c_idx,
                    });

                // Check hit
                if pointer_clicked {
                    if let Some(pos) = pointer_pos {
                        if contact_box.contains(pos) {
                            clicked_contact = Some((rung_idx, c_idx));
                        }
                    }
                }

                // Mask wire behind contact
                painter.rect_filled(contact_box, Rounding::same(3.0), CONTACT_FILL);

                let is_closed = contact.evaluate(&state.simulated_tags);
                let contact_stroke_color = if is_selected_contact {
                    SELECTION_AURA
                } else if is_closed {
                    ENERGIZED_GREEN
                } else {
                    Color32::from_rgb(0x8A, 0xA2, 0xB8)
                };

                painter.rect_stroke(
                    contact_box,
                    Rounding::same(3.0),
                    Stroke::new(
                        if is_selected_contact {
                            1.8_f32
                        } else {
                            1.0_f32
                        },
                        contact_stroke_color,
                    ),
                );

                // Render contact symbol glyphs
                match contact {
                    LadderContact::Xic { tag } => {
                        // -[ ]-
                        painter.line_segment(
                            [pos2(cx - 16.0, rung_y - 8.0), pos2(cx - 16.0, rung_y + 8.0)],
                            Stroke::new(2.0_f32, contact_stroke_color),
                        );
                        painter.line_segment(
                            [pos2(cx + 16.0, rung_y - 8.0), pos2(cx + 16.0, rung_y + 8.0)],
                            Stroke::new(2.0_f32, contact_stroke_color),
                        );
                        painter.text(
                            pos2(cx, rung_y - 10.0),
                            Align2::CENTER_BOTTOM,
                            tag,
                            FontId::proportional(9.5),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(cx, rung_y + 8.0),
                            Align2::CENTER_TOP,
                            if is_closed { "TRUE" } else { "FALSE" },
                            FontId::proportional(8.5),
                            if is_closed {
                                ENERGIZED_GREEN
                            } else {
                                Color32::GRAY
                            },
                        );
                    }
                    LadderContact::Xio { tag } => {
                        // -[/]-
                        painter.line_segment(
                            [pos2(cx - 16.0, rung_y - 8.0), pos2(cx - 16.0, rung_y + 8.0)],
                            Stroke::new(2.0_f32, contact_stroke_color),
                        );
                        painter.line_segment(
                            [pos2(cx + 16.0, rung_y - 8.0), pos2(cx + 16.0, rung_y + 8.0)],
                            Stroke::new(2.0_f32, contact_stroke_color),
                        );
                        // Diagonal slash
                        painter.line_segment(
                            [pos2(cx - 14.0, rung_y + 8.0), pos2(cx + 14.0, rung_y - 8.0)],
                            Stroke::new(1.8_f32, contact_stroke_color),
                        );
                        painter.text(
                            pos2(cx, rung_y - 10.0),
                            Align2::CENTER_BOTTOM,
                            tag,
                            FontId::proportional(9.5),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(cx, rung_y + 8.0),
                            Align2::CENTER_TOP,
                            if is_closed { "CLOSED" } else { "OPEN" },
                            FontId::proportional(8.5),
                            if is_closed {
                                ENERGIZED_GREEN
                            } else {
                                Color32::GRAY
                            },
                        );
                    }
                    LadderContact::Compare { tag, op, threshold } => {
                        // -[CMP]-
                        let op_str = match op {
                            CompareOp::Equal => "==",
                            CompareOp::NotEqual => "!=",
                            CompareOp::Greater => ">",
                            CompareOp::GreaterEqual => ">=",
                            CompareOp::Less => "<",
                            CompareOp::LessEqual => "<=",
                        };
                        let val = state.simulated_tags.get(tag).copied().unwrap_or(0.0);
                        painter.text(
                            pos2(cx, rung_y - 8.0),
                            Align2::CENTER_BOTTOM,
                            format!("{tag} {op_str} {threshold:.1}"),
                            FontId::proportional(9.0),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(cx, rung_y + 6.0),
                            Align2::CENTER_TOP,
                            format!("val={val:.1} ({})", if is_closed { "T" } else { "F" }),
                            FontId::proportional(8.5),
                            if is_closed {
                                ENERGIZED_GREEN
                            } else {
                                Color32::GRAY
                            },
                        );
                    }
                    LadderContact::CompareTags { tag, op, other } => {
                        // -[CMP A op B]-: both sides are tags; a missing side never closes.
                        let val = state.simulated_tags.get(tag).copied().unwrap_or(0.0);
                        let limit = state.simulated_tags.get(other).copied().unwrap_or(0.0);
                        painter.text(
                            pos2(cx, rung_y - 8.0),
                            Align2::CENTER_BOTTOM,
                            format!("{tag} {} {other}", op.symbol()),
                            FontId::proportional(9.0),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(cx, rung_y + 6.0),
                            Align2::CENTER_TOP,
                            format!(
                                "{val:.1} vs {limit:.1} ({})",
                                if is_closed { "T" } else { "F" }
                            ),
                            FontId::proportional(8.5),
                            if is_closed {
                                ENERGIZED_GREEN
                            } else {
                                Color32::GRAY
                            },
                        );
                    }
                }
            }

            // Draw coils along the right side of the rung
            let coil_spacing = 90.0;
            for (coil_idx, coil) in rung.coils.iter().enumerate() {
                let coil_x =
                    rail_right_x - 50.0 - ((rung.coils.len() - 1 - coil_idx) as f32 * coil_spacing);
                if coil_x < rail_left_x + 100.0 {
                    break;
                }

                let coil_box = Rect::from_center_size(pos2(coil_x, rung_y), vec2(70.0, 32.0));
                let is_selected_coil = state.selected_instruction
                    == Some(InstructionSelection::Coil {
                        rung_index: rung_idx,
                        coil_index: coil_idx,
                    });

                // Check hit
                if pointer_clicked {
                    if let Some(pos) = pointer_pos {
                        if coil_box.contains(pos) {
                            clicked_coil = Some((rung_idx, coil_idx));
                        }
                    }
                }

                // Mask wire behind coil
                painter.rect_filled(coil_box, Rounding::same(3.0), COIL_FILL);

                let coil_stroke_color = if is_selected_coil {
                    SELECTION_AURA
                } else if is_energized {
                    ENERGIZED_GREEN
                } else {
                    Color32::from_rgb(0x8A, 0xA2, 0xB8)
                };

                painter.rect_stroke(
                    coil_box,
                    Rounding::same(3.0),
                    Stroke::new(
                        if is_selected_coil { 1.8_f32 } else { 1.0_f32 },
                        coil_stroke_color,
                    ),
                );

                match coil {
                    LadderCoil::Ote { tag } => {
                        // -( )-
                        painter.circle_stroke(
                            pos2(coil_x, rung_y),
                            10.0,
                            Stroke::new(1.8_f32, coil_stroke_color),
                        );
                        painter.text(
                            pos2(coil_x, rung_y - 10.0),
                            Align2::CENTER_BOTTOM,
                            tag,
                            FontId::proportional(9.5),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(coil_x, rung_y + 8.0),
                            Align2::CENTER_TOP,
                            if is_energized { "ON" } else { "OFF" },
                            FontId::proportional(8.5),
                            if is_energized {
                                ENERGIZED_GREEN
                            } else {
                                Color32::GRAY
                            },
                        );
                    }
                    LadderCoil::Otl { tag } => {
                        // -(L)-
                        painter.circle_stroke(
                            pos2(coil_x, rung_y),
                            10.0,
                            Stroke::new(1.8_f32, coil_stroke_color),
                        );
                        painter.text(
                            pos2(coil_x, rung_y),
                            Align2::CENTER_CENTER,
                            "L",
                            FontId::proportional(10.0),
                            coil_stroke_color,
                        );
                        painter.text(
                            pos2(coil_x, rung_y - 10.0),
                            Align2::CENTER_BOTTOM,
                            tag,
                            FontId::proportional(9.5),
                            Color32::WHITE,
                        );
                    }
                    LadderCoil::Otu { tag } => {
                        // -(U)-
                        painter.circle_stroke(
                            pos2(coil_x, rung_y),
                            10.0,
                            Stroke::new(1.8_f32, coil_stroke_color),
                        );
                        painter.text(
                            pos2(coil_x, rung_y),
                            Align2::CENTER_CENTER,
                            "U",
                            FontId::proportional(10.0),
                            coil_stroke_color,
                        );
                        painter.text(
                            pos2(coil_x, rung_y - 10.0),
                            Align2::CENTER_BOTTOM,
                            tag,
                            FontId::proportional(9.5),
                            Color32::WHITE,
                        );
                    }
                    LadderCoil::Ton {
                        timer_tag,
                        preset_ms,
                        accumulated_ms,
                    } => {
                        // -[TON]-
                        let current_acc = state
                            .simulated_tags
                            .get(&format!("{timer_tag}.ACC"))
                            .copied()
                            .unwrap_or(*accumulated_ms);
                        let dn = state
                            .simulated_tags
                            .get(&format!("{timer_tag}.DN"))
                            .copied()
                            .unwrap_or(0.0)
                            > 0.5;

                        painter.text(
                            pos2(coil_x, rung_y - 8.0),
                            Align2::CENTER_BOTTOM,
                            format!("TON {timer_tag}"),
                            FontId::proportional(9.0),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(coil_x, rung_y + 6.0),
                            Align2::CENTER_TOP,
                            format!(
                                "{current_acc:.0}/{preset_ms:.0}ms (DN:{})",
                                if dn { "1" } else { "0" }
                            ),
                            FontId::proportional(8.5),
                            if dn { ENERGIZED_GREEN } else { Color32::GRAY },
                        );
                    }
                    LadderCoil::Ctu {
                        counter_tag,
                        preset,
                    } => {
                        // -[CTU]-: rising-edge count against a preset.
                        let acc = state
                            .simulated_tags
                            .get(&format!("{counter_tag}.ACC"))
                            .copied()
                            .unwrap_or(0.0);
                        painter.text(
                            pos2(coil_x, rung_y - 8.0),
                            Align2::CENTER_BOTTOM,
                            format!("CTU {counter_tag}"),
                            FontId::proportional(9.0),
                            Color32::WHITE,
                        );
                        painter.text(
                            pos2(coil_x, rung_y + 6.0),
                            Align2::CENTER_TOP,
                            format!("{acc:.0}/{preset:.0}"),
                            FontId::proportional(8.5),
                            if acc >= *preset {
                                ENERGIZED_GREEN
                            } else {
                                Color32::GRAY
                            },
                        );
                    }
                    LadderCoil::Res { counter_tag } => {
                        painter.text(
                            pos2(coil_x, rung_y - 8.0),
                            Align2::CENTER_BOTTOM,
                            format!("RES {counter_tag}"),
                            FontId::proportional(9.0),
                            Color32::WHITE,
                        );
                    }
                }
            }
        }

        // Apply hit selections
        if let Some((r, c)) = clicked_contact {
            state.selected_rung_index = Some(r);
            state.selected_instruction = Some(InstructionSelection::Contact {
                rung_index: r,
                contact_index: c,
            });
        } else if let Some((r, c)) = clicked_coil {
            state.selected_rung_index = Some(r);
            state.selected_instruction = Some(InstructionSelection::Coil {
                rung_index: r,
                coil_index: c,
            });
        } else if let Some(r) = clicked_rung {
            state.selected_rung_index = Some(r);
            state.selected_instruction = None;
        }
    }

    /// Renders rung authoring controls (add contact, add coil, move, delete).
    fn render_rung_editor(
        ui: &mut Ui,
        state: &mut LadderLogicInspectorState,
        card: &mut SpellbookCard,
    ) {
        if let Some(rung_idx) = state.selected_rung_index {
            if rung_idx < card.ladder_rungs.len() {
                ui.horizontal(|ui| {
                    ui.label(format!("Editing Rung {}:", rung_idx));
                    ui.text_edit_singleline(&mut card.ladder_rungs[rung_idx].comment);

                    if ui.button("▲ Move Up").clicked() && rung_idx > 0 {
                        card.ladder_rungs.swap(rung_idx, rung_idx - 1);
                        state.selected_rung_index = Some(rung_idx - 1);
                    }
                    if ui.button("▼ Move Down").clicked() && rung_idx + 1 < card.ladder_rungs.len()
                    {
                        card.ladder_rungs.swap(rung_idx, rung_idx + 1);
                        state.selected_rung_index = Some(rung_idx + 1);
                    }
                    if ui.button("✖ Delete Rung").clicked() {
                        card.ladder_rungs.remove(rung_idx);
                        state.selected_rung_index = if card.ladder_rungs.is_empty() {
                            None
                        } else {
                            Some(rung_idx.saturating_sub(1))
                        };
                        state.selected_instruction = None;
                        return;
                    }
                });

                ui.add_space(4.0);

                // Add Contact section
                ui.group(|ui| {
                    ui.label("Add Input Contact:");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("contact_kind")
                            .selected_text(state.new_contact_kind.label())
                            .show_ui(ui, |ui| {
                                for choice in ContactKindChoice::ALL {
                                    ui.selectable_value(
                                        &mut state.new_contact_kind,
                                        choice,
                                        choice.label(),
                                    );
                                }
                            });

                        ui.label("Tag:");
                        ui.text_edit_singleline(&mut state.new_contact_tag);

                        if state.new_contact_kind == ContactKindChoice::Compare {
                            ui.label("Op:");
                            egui::ComboBox::from_id_salt("cmp_op")
                                .selected_text(format!("{:?}", state.new_compare_op))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut state.new_compare_op,
                                        CompareOp::Equal,
                                        "Equal (==)",
                                    );
                                    ui.selectable_value(
                                        &mut state.new_compare_op,
                                        CompareOp::NotEqual,
                                        "NotEqual (!=)",
                                    );
                                    ui.selectable_value(
                                        &mut state.new_compare_op,
                                        CompareOp::Greater,
                                        "Greater (>)",
                                    );
                                    ui.selectable_value(
                                        &mut state.new_compare_op,
                                        CompareOp::GreaterEqual,
                                        "GreaterEqual (>=)",
                                    );
                                    ui.selectable_value(
                                        &mut state.new_compare_op,
                                        CompareOp::Less,
                                        "Less (<)",
                                    );
                                    ui.selectable_value(
                                        &mut state.new_compare_op,
                                        CompareOp::LessEqual,
                                        "LessEqual (<=)",
                                    );
                                });
                            ui.label("Threshold:");
                            ui.add(
                                egui::DragValue::new(&mut state.new_compare_threshold).speed(0.1),
                            );
                        }

                        if ui.button("+ Insert Contact").clicked() {
                            let contact = match state.new_contact_kind {
                                ContactKindChoice::Xic => LadderContact::Xic {
                                    tag: state.new_contact_tag.clone(),
                                },
                                ContactKindChoice::Xio => LadderContact::Xio {
                                    tag: state.new_contact_tag.clone(),
                                },
                                ContactKindChoice::Compare => LadderContact::Compare {
                                    tag: state.new_contact_tag.clone(),
                                    op: state.new_compare_op,
                                    threshold: state.new_compare_threshold,
                                },
                            };
                            card.ladder_rungs[rung_idx].contacts.push(contact);
                            state.status_message =
                                Some((format!("Added contact to Rung {}", rung_idx), false));
                        }
                    });
                });

                ui.add_space(4.0);

                // Add Coil section
                ui.group(|ui| {
                    ui.label("Add Output Coil:");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("coil_kind")
                            .selected_text(state.new_coil_kind.label())
                            .show_ui(ui, |ui| {
                                for choice in CoilKindChoice::ALL {
                                    ui.selectable_value(
                                        &mut state.new_coil_kind,
                                        choice,
                                        choice.label(),
                                    );
                                }
                            });

                        ui.label("Tag:");
                        ui.text_edit_singleline(&mut state.new_coil_tag);

                        if state.new_coil_kind == CoilKindChoice::Ton {
                            ui.label("Preset (ms):");
                            ui.add(
                                egui::DragValue::new(&mut state.new_ton_preset_ms)
                                    .speed(50.0)
                                    .range(10.0..=60000.0),
                            );
                        }

                        if ui.button("+ Insert Coil").clicked() {
                            let coil = match state.new_coil_kind {
                                CoilKindChoice::Ote => LadderCoil::Ote {
                                    tag: state.new_coil_tag.clone(),
                                },
                                CoilKindChoice::Otl => LadderCoil::Otl {
                                    tag: state.new_coil_tag.clone(),
                                },
                                CoilKindChoice::Otu => LadderCoil::Otu {
                                    tag: state.new_coil_tag.clone(),
                                },
                                CoilKindChoice::Ton => LadderCoil::Ton {
                                    timer_tag: state.new_coil_tag.clone(),
                                    preset_ms: state.new_ton_preset_ms,
                                    accumulated_ms: 0.0,
                                },
                            };
                            card.ladder_rungs[rung_idx].coils.push(coil);
                            state.status_message =
                                Some((format!("Added coil to Rung {}", rung_idx), false));
                        }
                    });
                });

                // Selected Instruction Details
                if let Some(sel) = state.selected_instruction {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| match sel {
                        InstructionSelection::Contact {
                            rung_index,
                            contact_index,
                        } => {
                            if rung_index < card.ladder_rungs.len()
                                && contact_index < card.ladder_rungs[rung_index].contacts.len()
                            {
                                ui.label(format!(
                                    "Selected Contact: #{contact_index} on Rung #{rung_index}"
                                ));
                                if ui.button("Delete Contact").clicked() {
                                    card.ladder_rungs[rung_index].contacts.remove(contact_index);
                                    state.selected_instruction = None;
                                }
                            }
                        }
                        InstructionSelection::Coil {
                            rung_index,
                            coil_index,
                        } => {
                            if rung_index < card.ladder_rungs.len()
                                && coil_index < card.ladder_rungs[rung_index].coils.len()
                            {
                                ui.label(format!(
                                    "Selected Coil: #{coil_index} on Rung #{rung_index}"
                                ));
                                if ui.button("Delete Coil").clicked() {
                                    card.ladder_rungs[rung_index].coils.remove(coil_index);
                                    state.selected_instruction = None;
                                }
                            }
                        }
                    });
                }
            }
        }

        ui.add_space(8.0);
        // Append Rung section
        ui.horizontal(|ui| {
            ui.label("New Rung Comment:");
            ui.text_edit_singleline(&mut state.new_rung_comment);
            if ui.button("+ Append Rung to Card").clicked() {
                let next_idx = card.ladder_rungs.len();
                let rung = LadderRung::new(next_idx, state.new_rung_comment.clone());
                card.ladder_rungs.push(rung);
                state.selected_rung_index = Some(next_idx);
                state.selected_instruction = None;
                state.status_message = Some((format!("Appended Rung {}", next_idx), false));
            }
        });
    }

    /// Renders the live tag simulator, value force table, and scan executor.
    fn render_tag_simulation_bench(
        ui: &mut Ui,
        state: &mut LadderLogicInspectorState,
        card: &mut SpellbookCard,
    ) {
        ui.horizontal(|ui| {
            if ui.button("▶ Single Scan Cycle (50ms)").clicked() {
                let report = Self::evaluate_dry_run_diagnostics(state, card, 50.0);
                state.status_message = Some((
                    format!(
                        "Scan executed ({} rungs, {} energized, {} blocked contacts)",
                        report.rung_results.len(),
                        report.energized_rung_count,
                        report.blocked_contacts.len()
                    ),
                    false,
                ));
            }

            ui.checkbox(&mut state.auto_scan, "Continuous Auto-Scan");

            if ui.button("Reset Standard Tags").clicked() {
                *state = LadderLogicInspectorState::default();
            }

            if ui.button("Clear Tags").clicked() {
                state.simulated_tags.clear();
            }
        });

        if let Some(ref report) = state.last_dry_run_report {
            ui.add_space(4.0);
            if report.blocked_contacts.is_empty() {
                ui.colored_label(
                    ENERGIZED_GREEN,
                    format!(
                        "✓ All evaluated contacts conducted ({} coil delta(s) committed)",
                        report.committed_coil_deltas.len()
                    ),
                );
            } else {
                for bc in &report.blocked_contacts {
                    ui.colored_label(
                        DE_ENERGIZED_RED,
                        format!(
                            "✗ Blocked Rung #{} Contact #{}: '{}' actual={:.2} (expected {})",
                            bc.rung_index, bc.contact_index, bc.tag, bc.actual, bc.expected
                        ),
                    );
                }
            }
        }

        ui.add_space(4.0);

        // Tags table
        egui::Grid::new("simulated_tags_grid")
            .striped(true)
            .min_col_width(120.0)
            .show(ui, |ui| {
                ui.strong("Tag Name");
                ui.strong("Current Value");
                ui.strong("Quick Bit Force");
                ui.strong("Action");
                ui.end_row();

                let mut to_remove = None;
                let tags_snapshot: Vec<(String, f64)> = state
                    .simulated_tags
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();

                for (name, val) in tags_snapshot {
                    ui.label(&name);

                    let mut current_val = val;
                    if ui
                        .add(egui::DragValue::new(&mut current_val).speed(0.1))
                        .changed()
                    {
                        state.simulated_tags.insert(name.clone(), current_val);
                    }

                    // Quick Toggle button
                    let is_high = val > 0.5;
                    let toggle_label = if is_high { "[1] -> [0]" } else { "[0] -> [1]" };
                    let btn_color = if is_high {
                        ENERGIZED_GREEN
                    } else {
                        DE_ENERGIZED_RED
                    };
                    if ui.colored_label(btn_color, toggle_label).clicked() {
                        let new_val = if is_high { 0.0 } else { 1.0 };
                        state.simulated_tags.insert(name.clone(), new_val);
                    }

                    if ui.button("Remove").clicked() {
                        to_remove = Some(name.clone());
                    }
                    ui.end_row();
                }

                if let Some(rem) = to_remove {
                    state.simulated_tags.remove(&rem);
                }
            });

        ui.add_space(4.0);

        // Add custom tag row
        ui.horizontal(|ui| {
            ui.label("Add Tag:");
            ui.text_edit_singleline(&mut state.new_custom_tag_name);
            ui.label("Value:");
            ui.add(egui::DragValue::new(&mut state.new_custom_tag_value).speed(0.1));
            if ui.button("+ Add Custom Tag").clicked() && !state.new_custom_tag_name.is_empty() {
                state.simulated_tags.insert(
                    state.new_custom_tag_name.clone(),
                    state.new_custom_tag_value,
                );
            }
        });
    }

    /// Serializes card ladder rungs to standard TOML string format.
    pub fn export_rungs_to_toml(rungs: &[LadderRung]) -> Result<String, toml::ser::Error> {
        #[derive(Serialize)]
        struct RungContainer<'a> {
            rungs: &'a [LadderRung],
        }
        toml::to_string_pretty(&RungContainer { rungs })
    }

    /// Deserializes card ladder rungs from standard TOML string format.
    pub fn import_rungs_from_toml(toml_str: &str) -> Result<Vec<LadderRung>, toml::de::Error> {
        #[derive(Deserialize)]
        struct RungContainer {
            rungs: Vec<LadderRung>,
        }
        let container: RungContainer = toml::from_str(toml_str)?;
        Ok(container.rungs)
    }

    /// Renders TOML export/import interface.
    fn render_toml_io(
        ui: &mut Ui,
        state: &mut LadderLogicInspectorState,
        card: &mut SpellbookCard,
    ) {
        ui.horizontal(|ui| {
            if ui.button("Export Rungs to TOML").clicked() {
                match Self::export_rungs_to_toml(&card.ladder_rungs) {
                    Ok(toml_str) => {
                        state.toml_buffer = toml_str;
                        state.status_message =
                            Some(("Exported rungs to TOML buffer".into(), false));
                    }
                    Err(e) => {
                        state.status_message = Some((format!("Export failed: {e}"), true));
                    }
                }
            }

            if ui.button("Import Rungs from TOML").clicked() {
                match Self::import_rungs_from_toml(&state.toml_buffer) {
                    Ok(rungs) => {
                        let count = rungs.len();
                        card.ladder_rungs = rungs;
                        state.selected_rung_index = if count > 0 { Some(0) } else { None };
                        state.selected_instruction = None;
                        state.status_message = Some((format!("Imported {count} rungs"), false));
                    }
                    Err(e) => {
                        state.status_message = Some((format!("Import failed: {e}"), true));
                    }
                }
            }
        });

        ui.add_space(4.0);
        ui.text_edit_multiline(&mut state.toml_buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::folio::{CardSchool, CompareOp};

    #[test]
    fn test_inspector_state_default() {
        let state = LadderLogicInspectorState::default();
        assert!(state.simulated_tags.contains_key("target.foreground"));
        assert!(state.simulated_tags.contains_key("SYS.IN_COMBAT"));
        assert!(state.simulated_tags.contains_key("COMBAT.PIPS"));
        assert_eq!(state.selected_rung_index, Some(0));
        assert!(!state.auto_scan);
    }

    #[test]
    fn test_contact_kind_choices_and_labels() {
        assert_eq!(ContactKindChoice::ALL.len(), 3);
        assert!(ContactKindChoice::Xic.label().contains("XIC"));
        assert!(ContactKindChoice::Xio.label().contains("XIO"));
        assert!(ContactKindChoice::Compare.label().contains("CMP"));

        assert_eq!(CoilKindChoice::ALL.len(), 4);
        assert!(CoilKindChoice::Ote.label().contains("OTE"));
        assert!(CoilKindChoice::Otl.label().contains("OTL"));
        assert!(CoilKindChoice::Otu.label().contains("OTU"));
        assert!(CoilKindChoice::Ton.label().contains("TON"));
    }

    #[test]
    fn test_toml_export_and_import_roundtrip() {
        let mut rungs = Vec::new();
        let rung0 = LadderRung::new(0, "Safety Supervisor Interlock")
            .with_contact(LadderContact::Xic {
                tag: "target.foreground".into(),
            })
            .with_contact(LadderContact::Xio {
                tag: "supervisor.paused".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: "card.authorized".into(),
            });
        rungs.push(rung0);

        let rung1 = LadderRung::new(1, "Pip Count Threshold Gate")
            .with_contact(LadderContact::Compare {
                tag: "COMBAT.PIPS".into(),
                op: CompareOp::GreaterEqual,
                threshold: 4.0,
            })
            .with_coil(LadderCoil::Ton {
                timer_tag: "T4:0".into(),
                preset_ms: 1500.0,
                accumulated_ms: 0.0,
            });
        rungs.push(rung1);

        let toml_str = LadderLogicInspector::export_rungs_to_toml(&rungs)
            .expect("serialization should succeed");
        assert!(toml_str.contains("Safety Supervisor Interlock"));
        assert!(toml_str.contains("Pip Count Threshold Gate"));

        let imported_rungs = LadderLogicInspector::import_rungs_from_toml(&toml_str)
            .expect("deserialization should succeed");
        assert_eq!(imported_rungs.len(), 2);
        assert_eq!(imported_rungs[0].comment, "Safety Supervisor Interlock");
        assert_eq!(imported_rungs[1].comment, "Pip Count Threshold Gate");
        assert_eq!(imported_rungs[0].contacts.len(), 2);
        assert_eq!(imported_rungs[1].contacts.len(), 1);
        assert_eq!(imported_rungs[1].coils.len(), 1);
    }

    #[test]
    fn test_single_scan_cycle_evaluation() {
        let mut card = SpellbookCard::new("card_test", "Test Card", 4, 85, CardSchool::Fire);
        let rung = LadderRung::new(0, "Authorize Cast")
            .with_contact(LadderContact::Xic {
                tag: "target.foreground".into(),
            })
            .with_contact(LadderContact::Xio {
                tag: "supervisor.paused".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: "CMD.CAST_AUTHORIZED".into(),
            });
        card.add_rung(rung);

        let mut state = LadderLogicInspectorState::default();
        // target.foreground is 1.0, supervisor.paused is 0.0
        let results = card.scan_ladder_logic(&mut state.simulated_tags, 50.0);
        assert_eq!(results.len(), 1);
        assert!(results[0].energized);
        assert_eq!(state.simulated_tags.get("CMD.CAST_AUTHORIZED"), Some(&1.0));

        // Now pause supervisor
        state.simulated_tags.insert("supervisor.paused".into(), 1.0);
        let diag = LadderLogicInspector::evaluate_dry_run_diagnostics(&mut state, &card, 50.0);
        assert_eq!(diag.energized_rung_count, 0);
        assert_eq!(diag.blocked_contacts.len(), 1);
        assert_eq!(diag.blocked_contacts[0].tag, "supervisor.paused");
        assert_eq!(state.simulated_tags.get("CMD.CAST_AUTHORIZED"), Some(&0.0));
    }
}
