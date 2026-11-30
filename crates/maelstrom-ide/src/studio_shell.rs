//! `studio_shell`: Game-neutral 4-zone Maelstrom Studio IDE model (`PROP-RUST-UI-01`)
//! with Obsidian/Cyan telemetry palette, VS Code-style Command Palette (`Ctrl+Shift+P`),
//! `BizHawk TAStudio`-style `InputRoll` frame scrubber, and Workload Presets.

use egui::Color32;
use serde::{Deserialize, Serialize};

/// Obsidian + Cyan telemetry palette (`PROP-RUST-UI-01`).
pub struct StudioTheme;

impl StudioTheme {
    pub const OBSIDIAN_BG: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x14);
    pub const PANEL_BG: Color32 = Color32::from_rgb(0x12, 0x17, 0x21);
    pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x00, 0xE5, 0xFF);
    pub const STATUS_OK: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);
    pub const STATUS_WARN: Color32 = Color32::from_rgb(0xF3, 0x9C, 0x12);
    pub const STATUS_FAULT: Color32 = Color32::from_rgb(0xE7, 0x4C, 0x3C);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioZone {
    LeftWorkspaceTree,
    CenterCaptureViewport,
    RightTelemetryInspector,
    BottomInputRollAndLogs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkloadPreset {
    KineticLoop60Hz,
    Wizard101Combat,
    UnseenGameOnboarding,
}

impl WorkloadPreset {
    pub fn defaults(self) -> (u8, u8, u8) {
        // (latency_strictness, determinism_priority, environment_novelty)
        match self {
            Self::KineticLoop60Hz => (95, 90, 15),
            Self::Wizard101Combat => (80, 85, 35),
            Self::UnseenGameOnboarding => (55, 65, 90),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputRollEntry {
    pub frame_index: u64,
    pub timestamp_ms: u64,
    pub input_summary: String,
    pub drive_mode: String,
    pub active_card_id: String,
    pub shadow_disagreement: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioCommand {
    pub id: String,
    pub label: String,
    pub shortcut: Option<String>,
}

/// Pure-state model for the 4-zone Maelstrom Studio shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioShellState {
    pub active_workspace: Option<String>,
    pub preset: WorkloadPreset,
    pub latency_strictness: u8,
    pub determinism_priority: u8,
    pub environment_novelty: u8,
    pub command_palette_open: bool,
    pub command_query: String,
    pub commands: Vec<StudioCommand>,
    pub input_roll: Vec<InputRollEntry>,
    pub selected_frame: usize,
}

impl Default for StudioShellState {
    fn default() -> Self {
        let (lat, det, nov) = WorkloadPreset::Wizard101Combat.defaults();
        Self {
            active_workspace: None,
            preset: WorkloadPreset::Wizard101Combat,
            latency_strictness: lat,
            determinism_priority: det,
            environment_novelty: nov,
            command_palette_open: false,
            command_query: String::new(),
            commands: vec![
                StudioCommand {
                    id: "workspace.attach".into(),
                    label: "Attach Target Window".into(),
                    shortcut: Some("Ctrl+Shift+A".into()),
                },
                StudioCommand {
                    id: "mode.shadow".into(),
                    label: "Toggle Shadow Mode (Observe Only)".into(),
                    shortcut: Some("Ctrl+Shift+S".into()),
                },
                StudioCommand {
                    id: "scorecard.run".into(),
                    label: "Run Replay Scorecard".into(),
                    shortcut: Some("Ctrl+Shift+R".into()),
                },
                StudioCommand {
                    id: "safety.boss_key".into(),
                    label: "Emergency Stop / Release Lease".into(),
                    shortcut: Some("F12".into()),
                },
            ],
            input_roll: Vec::new(),
            selected_frame: 0,
        }
    }
}

impl StudioShellState {
    pub fn apply_preset(&mut self, preset: WorkloadPreset) {
        self.preset = preset;
        let (lat, det, nov) = preset.defaults();
        self.latency_strictness = lat;
        self.determinism_priority = det;
        self.environment_novelty = nov;
    }

    pub fn filtered_commands(&self) -> Vec<&StudioCommand> {
        let q = self.command_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.commands.iter().collect();
        }
        self.commands
            .iter()
            .filter(|c| {
                c.label.to_ascii_lowercase().contains(&q) || c.id.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn push_input_roll(&mut self, entry: InputRollEntry) {
        self.input_roll.push(entry);
        self.selected_frame = self.input_roll.len().saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_shell_filters_command_palette_applies_presets_and_tracks_input_roll() {
        let mut shell = StudioShellState::default();
        shell.apply_preset(WorkloadPreset::KineticLoop60Hz);
        assert_eq!(shell.latency_strictness, 95);

        shell.command_query = "shadow".into();
        let hits = shell.filtered_commands();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "mode.shadow");

        shell.push_input_roll(InputRollEntry {
            frame_index: 42,
            timestamp_ms: 700,
            input_summary: "W+MouseDx(4)".into(),
            drive_mode: "Go".into(),
            active_card_id: "mc.walk_tree".into(),
            shadow_disagreement: true,
        });
        assert_eq!(shell.selected_frame, 0);
        assert!(shell.input_roll[0].shadow_disagreement);
    }
}
