//! `maelstrom-ide`: Dockable Wizard101 Arcane Spellbook IDE workspace using egui_tiles.

use eframe::{self, App};
use egui::{self, CentralPanel, Color32, Context, Stroke, TopBottomPanel, Visuals, WidgetText};
use egui_tiles::{Behavior, TileId, Tree, UiResponse};
use maelstrom_core::{
    AutomationSchool, CardEnchantment, CardPayload, Deck, ExecutionMode, MacroCard,
};
use maelstrom_fallback::maelstrom_bridge::NativeHostState;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;
mod native_poll;
mod operations;
pub mod round_table;
use native_poll::NativePoll;
/// Bootstrap executor for the offline Operations pane.
pub use operations::Execute as OperationsExecutor;

pub mod combat_queue_sequencer;
pub mod duel_circle_painter;
pub mod ladder_logic_inspector;
pub mod spellbook_painter;
pub mod studio_shell;
pub use combat_queue_sequencer::{
    CombatActionReceipt, CombatExecutionAction, CombatQueueSequencer, DamageEstimator,
    PipCalculator, SchoolAffinity,
};
pub use duel_circle_painter::{
    DuelCircleArenaState, DuelCircleCombatant, DuelCirclePainter, DuelCircleResponse,
};
pub use ladder_logic_inspector::{
    CoilKindChoice, ContactKindChoice, InstructionSelection, LadderLogicInspector,
    LadderLogicInspectorState,
};
pub use spellbook_painter::SpellbookPainter;

/// Configuration for the IDE workspace.
#[derive(Debug, Clone)]
pub struct IdeWorkspaceConfig {
    /// Theme identifier ("spiral_spellbook").
    pub theme: String,
    /// Profile configuration file name.
    pub profile: String,
}

impl Default for IdeWorkspaceConfig {
    fn default() -> Self {
        Self {
            theme: "spiral_spellbook".to_string(),
            profile: "Wizard101.toml".to_string(),
        }
    }
}

/// Dockable panes of the native Studio workspace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IdePane {
    GameSwitcher,
    StudioWorkbench,
    Operations,
    RoundTable,
    DuelCircle,
    SpellbookLibrary,
    EnchantmentInspector,
    ArbiterTelemetry,
}

impl std::fmt::Display for IdePane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            IdePane::Operations => "Operations",
            IdePane::RoundTable => "Round Table",
            IdePane::GameSwitcher => "Activity Bar & Client Switcher",
            IdePane::StudioWorkbench => "Maelstrom Studio (4-Zone)",
            IdePane::DuelCircle => "Duel Circle (Execution Queue)",
            IdePane::SpellbookLibrary => "Spellbook Library (Available Cards)",
            IdePane::EnchantmentInspector => "Enchantment Inspector (Properties)",
            IdePane::ArbiterTelemetry => "Arbiter Telemetry & Native Host",
        };
        write!(f, "{}", s)
    }
}

/// Theme palette for Wizard101 Spiral Spellbook.
pub struct SpiralTheme;

impl SpiralTheme {
    pub const DARK_ARCANE_BG: Color32 = Color32::from_rgb(0x1A, 0x16, 0x2B);
    pub const GOLD_FILIGREE: Color32 = Color32::from_rgb(0xD4, 0xAF, 0x37);
    pub const COMBAT_CRIMSON: Color32 = Color32::from_rgb(0xC0, 0x39, 0x2B);
    pub const NAVIGATION_SAND: Color32 = Color32::from_rgb(0xD4, 0xAC, 0x0D);
    pub const ECONOMY_GOLD: Color32 = Color32::from_rgb(0xE6, 0x7E, 0x22);
    pub const MAINTENANCE_EMERALD: Color32 = Color32::from_rgb(0x27, 0xAE, 0x60);
    pub const METALOGIC_ASTRAL: Color32 = Color32::from_rgb(0x8E, 0x44, 0xAD);

    pub fn school_color(school: AutomationSchool) -> Color32 {
        match school {
            AutomationSchool::Combat => Self::COMBAT_CRIMSON,
            AutomationSchool::Navigation => Self::NAVIGATION_SAND,
            AutomationSchool::Economy => Self::ECONOMY_GOLD,
            AutomationSchool::Maintenance => Self::MAINTENANCE_EMERALD,
            AutomationSchool::MetaLogic => Self::METALOGIC_ASTRAL,
        }
    }

    pub fn apply(ctx: &Context) {
        let mut visuals = Visuals::dark();
        visuals.window_fill = Self::DARK_ARCANE_BG;
        visuals.panel_fill = Self::DARK_ARCANE_BG;
        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(0x23, 0x1E, 0x38);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Self::GOLD_FILIGREE);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(0x2C, 0x25, 0x44);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x3B, 0x32, 0x5C);
        visuals.widgets.active.bg_fill = Color32::from_rgb(0x4A, 0x3E, 0x73);
        ctx.set_visuals(visuals);
    }
}

/// In-memory state of the Spellbook IDE.
pub struct IdeState {
    operations: operations::View,
    round_table: round_table::View,
    pub active_deck: Deck,
    pub card_library: Vec<MacroCard>,
    pub selected_card_id: Option<Uuid>,
    pub selected_card_string_id: Option<String>,
    pub attached_client_title: String,
    pub is_running: bool,
    pub confidence_score: f32,
    pub arbitration_mode: String,
    pub client_state_log: Vec<String>,
    pub native_host_state: NativeHostState,
    pub last_poll_time: Option<Instant>,
    pub native_data_root: String,
    pub telemetry_visible: bool,
    pub is_polling: bool,
    pub spellbook_folio: maelstrom_core::folio::SpellbookFolio,
    pub duel_circle_arena: DuelCircleArenaState,
    pub ladder_inspector: LadderLogicInspectorState,
    pub studio_shell: studio_shell::StudioShellState,
    pub discovered_workspaces: Vec<String>,
    pub target_exe_query: String,
    /// Windows `(hwnd, pid)` returned by the latest read-only Win32 image probe.
    pub probed_windows: Vec<(u64, u32)>,
    pub host_live_status: Option<maelstrom_platform::deck_pipe_server::HostStatusSummary>,
    pub host_ll_hook_status: Option<maelstrom_platform::deck_pipe_server::LlHookStatusSummary>,
    pub multi_radix_preview: Box<maelstrom_core::multi_radix_frame::MultiRadixStateFrame>,
}

impl Default for IdeState {
    fn default() -> Self {
        let sample_cards = vec![
            MacroCard {
                id: Uuid::new_v4(),
                name: "Cast Meteor Strike".to_string(),
                school: AutomationSchool::Combat,
                pip_cost: 4,
                description: "Deal 305-345 Fire damage to all enemies".to_string(),
                mode: ExecutionMode::SequentialStep,
                payload: CardPayload::McpFunction {
                    tool_name: "evaluate_damage".to_string(),
                    arguments_json: r#"{"base_damage": 325.0, "enchant": 275.0}"#.to_string(),
                },
                default_enchantment: CardEnchantment::default(),
            },
            MacroCard {
                id: Uuid::new_v4(),
                name: "Probe Client Idle".to_string(),
                school: AutomationSchool::Maintenance,
                pip_cost: 0,
                description: "Read native client translator idle state".to_string(),
                mode: ExecutionMode::SequentialStep,
                payload: CardPayload::McpFunction {
                    tool_name: "read_client_idle".to_string(),
                    arguments_json: "{}".to_string(),
                },
                default_enchantment: CardEnchantment::default(),
            },
            MacroCard {
                id: Uuid::new_v4(),
                name: "Mark Teleport Location".to_string(),
                school: AutomationSchool::Navigation,
                pip_cost: 0,
                description: "Save current coordinates for instant recall".to_string(),
                mode: ExecutionMode::OneShot,
                payload: CardPayload::InputSequence(vec![]),
                default_enchantment: CardEnchantment::default(),
            },
            MacroCard {
                id: Uuid::new_v4(),
                name: "Potion Refill Loop".to_string(),
                school: AutomationSchool::Maintenance,
                pip_cost: 0,
                description: "Purchase potions at nearest vendor if mana is empty".to_string(),
                mode: ExecutionMode::ContinuousAura { interval_ms: 1000 },
                payload: CardPayload::InputSequence(vec![]),
                default_enchantment: CardEnchantment::default(),
            },
            MacroCard {
                id: Uuid::new_v4(),
                name: "Halfang Cave Enter".to_string(),
                school: AutomationSchool::Economy,
                pip_cost: 0,
                description: "Walk into cave sigil and await battle circle".to_string(),
                mode: ExecutionMode::SequentialStep,
                payload: CardPayload::McpFunction {
                    tool_name: "macro_press_key".to_string(),
                    arguments_json: r#"{"key": "x"}"#.to_string(),
                },
                default_enchantment: CardEnchantment::default(),
            },
        ];

        let active_deck = Deck {
            id: Uuid::new_v4(),
            name: "Halfang Farming Deck".to_string(),
            description: "High-yield gold farming loop in Vestrilund".to_string(),
            cards: sample_cards.clone(),
            loop_count: Some(50),
        };

        let spellbook_folio = maelstrom_core::folio::SpellbookFolio::from_deck(&active_deck);

        Self {
            active_deck,
            card_library: sample_cards,
            selected_card_id: None,
            selected_card_string_id: None,
            attached_client_title: "Observe / Disconnected (no host pipe bound)".to_string(),
            is_running: false,
            confidence_score: 0.94,
            arbitration_mode: "Fast Reflex (Local)".to_string(),
            client_state_log: vec![
                "[Bridge] Initialized native host pipe bridge listener".to_string()
            ],
            native_host_state: NativeHostState::default(),
            last_poll_time: None,
            operations: operations::View::default(),
            round_table: round_table::View::default(),
            native_data_root: String::new(),
            telemetry_visible: false,
            is_polling: false,
            spellbook_folio,
            duel_circle_arena: DuelCircleArenaState::default(),
            ladder_inspector: LadderLogicInspectorState::default(),
            studio_shell: studio_shell::StudioShellState::default(),
            discovered_workspaces: maelstrom_platform::deck_pipe_server::discover_local_workspaces(
                Path::new("games"),
            ),
            target_exe_query: "WizardGraphicalClient.exe".to_string(),
            probed_windows: Vec::new(),
            host_live_status: None,
            host_ll_hook_status: None,
            multi_radix_preview: Box::new(
                maelstrom_core::multi_radix_frame::MultiRadixStateFrame::new(),
            ),
        }
    }
}

impl IdeState {
    /// Save current active deck to a TOML file.
    pub fn save_deck_to_toml<P: AsRef<Path>>(&self, path: P) -> Result<(), String> {
        let serialized = toml::to_string_pretty(&self.active_deck)
            .map_err(|e| format!("Failed to serialize deck to TOML: {}", e))?;
        std::fs::write(path, serialized)
            .map_err(|e| format!("Failed to write deck file: {}", e))?;
        Ok(())
    }

    /// Load active deck from a TOML file.
    pub fn load_deck_from_toml<P: AsRef<Path>>(&mut self, path: P) -> Result<(), String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read deck file: {}", e))?;
        let deck: Deck = toml::from_str(&content)
            .map_err(|e| format!("Failed to deserialize deck from TOML: {}", e))?;
        self.active_deck = deck;
        self.spellbook_folio = maelstrom_core::folio::SpellbookFolio::from_deck(&self.active_deck);
        self.client_state_log.push(format!(
            "[Spellbook] Loaded deck: {}",
            self.active_deck.name
        ));
        Ok(())
    }

    /// Ingest fresh native host snapshot, preserving typed metadata and absent values.
    pub fn ingest_native_snapshot(&mut self, state: NativeHostState) {
        if self.native_host_state.identity_key() != state.identity_key()
            && state.identity_key().is_some()
        {
            self.client_state_log.push(format!(
                "[Host] Active Wizard: {} ({:?})",
                state.wizard_name.as_deref().unwrap_or("Unknown"),
                state.wizard_school.as_deref().unwrap_or("Unknown")
            ));
        }
        self.last_poll_time = Some(Instant::now());
        self.native_host_state = state;
        if self.client_state_log.len() > 100 {
            self.client_state_log
                .drain(..self.client_state_log.len() - 100);
        }
    }

    /// Refreshes `discovered_workspaces` from local `games/*/manifest.json` and merges any
    /// workspaces reported by `RustJobDeckHost` when `studio_shell.pipe_name` is configured.
    pub fn refresh_workspaces(&mut self, games_dir: &Path) {
        let mut slugs = maelstrom_platform::deck_pipe_server::discover_local_workspaces(games_dir);
        if !self.studio_shell.pipe_name.trim().is_empty() {
            if let Ok(raw) = studio_shell::StudioShellState::send_pipe_command(
                &self.studio_shell.pipe_name,
                r#"{"command":"workspaces"}"#,
            ) {
                for ws in maelstrom_platform::deck_pipe_server::parse_host_workspaces_response(&raw)
                {
                    if !slugs.iter().any(|s| s == &ws) {
                        slugs.push(ws);
                    }
                }
            }
        }
        slugs.sort();
        self.discovered_workspaces = slugs;
    }

    /// Queries `RustJobDeckHost` `"status"` over `studio_shell.pipe_name` and updates
    /// `host_live_status`, `attached_client_title`, and `is_running`.
    pub fn refresh_arbiter_from_pipe(
        &mut self,
    ) -> Result<maelstrom_platform::deck_pipe_server::HostStatusSummary, String> {
        let raw = studio_shell::StudioShellState::send_pipe_command(
            &self.studio_shell.pipe_name,
            r#"{"command":"status"}"#,
        )?;
        let summary = maelstrom_platform::deck_pipe_server::parse_host_status_response(&raw)
            .ok_or_else(|| format!("host status rejected: {raw}"))?;
        self.attached_client_title = format!(
            "Host: workspace={} | mode={} | hwnd={:?}",
            summary.selected_workspace.as_deref().unwrap_or("none"),
            summary.mode,
            summary.connected_hwnd
        );
        self.is_running = !summary.stopped && !summary.paused;
        if let Some(ref ws) = summary.selected_workspace {
            self.studio_shell.active_workspace = Some(ws.clone());
        }
        self.host_live_status = Some(summary.clone());
        if let Err(err) = self.refresh_ll_hook_status_from_pipe() {
            self.host_ll_hook_status = None;
            self.client_state_log
                .push(format!("[HostPipe] ll-hook-status unavailable: {err}"));
        }
        Ok(summary)
    }

    /// Configures `native_data_root`, `studio_shell.pipe_name`, and the durable Studio pending-step
    /// journal at `<data_root>/studio-pending-step.toml` (`STUDIO-KEYED-PIPE`, `P-25`).
    pub fn configure_host_data_root(&mut self, data_root: &Path) -> Result<Option<String>, String> {
        let res = self.studio_shell.bind_host_data_root(data_root);
        match &res {
            Ok(Some(key)) => {
                self.native_data_root = data_root.display().to_string();
                self.client_state_log.push(format!(
                    "[HostPipe] Recovered unresolved pending step key '{key}' from {}",
                    data_root.display()
                ));
            }
            Ok(None) => {
                self.native_data_root = data_root.display().to_string();
            }
            Err(err) => self.client_state_log.push(format!(
                "[HostPipe] Reconciliation hold on data root bind: {err}"
            )),
        }
        res
    }

    /// Sends one keyed `"step"` over `studio_shell.pipe_name`, retaining the caller `request_id`
    /// across transient transport retries and unconfirmed/reconciliation-required outcomes (`P-21`).
    ///
    /// When `native_data_root` is populated, ensures `<native_data_root>/studio-pending-step.toml`
    /// is bound first so any unresolved key from a prior Studio exit is recovered before sending.
    pub fn step_host_pipe_once(
        &mut self,
    ) -> Result<maelstrom_platform::deck_pipe_server::KeyedStepOutcome, String> {
        let root_trimmed = self.native_data_root.trim().to_string();
        if !root_trimmed.is_empty() {
            self.studio_shell
                .ensure_pending_step_journal_for_root(Path::new(&root_trimmed))?;
            self.studio_shell.host_data_root_input = root_trimmed;
        }
        let pipe = self.studio_shell.pipe_name.clone();
        let outcome = self.studio_shell.step_with_stable_key(3, |payload| {
            studio_shell::StudioShellState::send_pipe_command(&pipe, payload)
        })?;
        self.client_state_log
            .push(format!("[HostPipe] keyed step -> {outcome:?}"));
        let _ = self.refresh_arbiter_from_pipe();
        Ok(outcome)
    }

    /// Explicit operator acknowledgement clearing an active reconciliation hold or pending step
    /// key and its durable on-disk journal (`P-23`).
    pub fn acknowledge_step_reconciliation_hold(&mut self) -> Result<Option<String>, String> {
        let cleared = self.studio_shell.acknowledge_step_reconciliation()?;
        self.client_state_log.push(format!(
            "[HostPipe] Operator acknowledged step reconciliation (cleared={:?})",
            cleared
        ));
        Ok(cleared)
    }

    /// Queries `RustJobDeckHost` `"ll-hook-status"` over `studio_shell.pipe_name` and updates
    /// `host_ll_hook_status` fail-closed (clearing to `None` on transport or schema error).
    pub fn refresh_ll_hook_status_from_pipe(
        &mut self,
    ) -> Result<maelstrom_platform::deck_pipe_server::LlHookStatusSummary, String> {
        if self.studio_shell.pipe_name.trim().is_empty() {
            self.host_ll_hook_status = None;
            return Err("host pipe unbound".to_string());
        }
        let raw = studio_shell::StudioShellState::send_pipe_command(
            &self.studio_shell.pipe_name,
            r#"{"command":"ll-hook-status"}"#,
        )
        .inspect_err(|_| self.host_ll_hook_status = None)?;
        match maelstrom_platform::deck_pipe_server::parse_ll_hook_status_response(&raw) {
            Ok(status) => {
                self.host_ll_hook_status = Some(status);
                Ok(status)
            }
            Err(err) => {
                self.host_ll_hook_status = None;
                Err(err)
            }
        }
    }

    /// Explicit operator action (owner decision 2026-12-02) sending `"ll-hook-reset"` to clear
    /// the Escape hard-stop and human-takeover latches on `RustJobDeckHost`, then verifying the
    /// post-condition via `"ll-hook-status"`. Fails closed when unbound or while `stopped` is set.
    pub fn reset_ll_hook_latches_from_pipe(
        &mut self,
    ) -> Result<maelstrom_platform::deck_pipe_server::LlHookStatusSummary, String> {
        if self.studio_shell.pipe_name.trim().is_empty() {
            return Err("host pipe unbound".to_string());
        }
        let raw = studio_shell::StudioShellState::send_pipe_command(
            &self.studio_shell.pipe_name,
            r#"{"command":"ll-hook-reset"}"#,
        )?;
        self.studio_shell.last_pipe_response = Some(raw.clone());
        if let Err(err) = maelstrom_platform::deck_pipe_server::parse_ll_hook_reset_response(&raw) {
            self.client_state_log
                .push(format!("[Safety] ll-hook-reset refused: {err}"));
            return Err(err);
        }
        let verified = self.refresh_ll_hook_status_from_pipe()?;
        if verified.hard_stop || verified.human_takeover {
            let err = "ll-hook-reset post-condition failed: latch still set".to_string();
            self.client_state_log.push(format!("[Safety] {err}"));
            return Err(err);
        }
        self.client_state_log.push(
            "[Safety] Operator cleared Escape hard-stop / human-takeover latches on RustJobDeckHost"
                .to_string(),
        );
        Ok(verified)
    }

    /// Selects a workspace locally and, when `studio_shell.pipe_name` is bound, synchronizes
    /// `"adapter-select"` + `"status"` against the live `RustJobDeckHost`.
    pub fn select_workspace_live_or_local(&mut self, slug: &str) {
        self.studio_shell.active_workspace = Some(slug.to_string());
        if self.studio_shell.pipe_name.trim().is_empty() {
            self.attached_client_title = format!("Local Workspace: {slug} (Observe / offline)");
            self.client_state_log.push(format!(
                "[Workspace] Selected local pack '{slug}' (no pipe bound)"
            ));
            return;
        }
        let cmd = format!(r#"{{"command":"adapter-select","slug":"{slug}"}}"#);
        match studio_shell::StudioShellState::send_pipe_command(&self.studio_shell.pipe_name, &cmd)
        {
            Ok(resp) => {
                self.studio_shell.last_pipe_response = Some(resp);
                let _ = self.refresh_arbiter_from_pipe();
                self.client_state_log.push(format!(
                    "[HostPipe] Selected workspace '{slug}' on RustJobDeckHost"
                ));
            }
            Err(err) => {
                self.client_state_log
                    .push(format!("[HostPipe] adapter-select '{slug}' failed: {err}"));
            }
        }
    }

    /// Read-only Win32 process-image window probe (`Observe` safe, zero OS input).
    pub fn probe_client_windows_for_image(&mut self, exe_name: &str) -> usize {
        let matches =
            maelstrom_platform::onboard_attach::enumerate_windows_by_process_image(exe_name);
        self.probed_windows = matches.clone();
        if let Some(&(hwnd, pid)) = matches.first() {
            self.studio_shell.onboarding.attached_exe = Some(exe_name.to_string());
            self.studio_shell.onboarding.attached_hwnd = Some(hwnd);
            self.attached_client_title =
                format!("{exe_name} (hwnd=0x{hwnd:X}, pid={pid}, Observe)");
            self.client_state_log.push(format!(
                "[Win32Probe] Found {} window(s) for {exe_name} (first hwnd=0x{hwnd:X}, pid={pid})",
                matches.len()
            ));
        } else {
            self.client_state_log.push(format!(
                "[Win32Probe] 0 visible windows matched '{exe_name}'"
            ));
        }
        matches.len()
    }

    /// Selects a probed window `(hwnd, pid)` in Observe mode and, when `studio_shell.pipe_name`
    /// is bound, sends `"connect"` over the host pipe and refreshes arbiter status (failing
    /// closed on `hwnd == 0` or a rejected pipe reply).
    pub fn attach_probed_window_observe(&mut self, hwnd: u64, pid: u32) -> Result<String, String> {
        if hwnd == 0 {
            return Err("invalid hwnd (0)".to_string());
        }
        let exe = self
            .studio_shell
            .onboarding
            .attached_exe
            .clone()
            .unwrap_or_else(|| self.target_exe_query.clone());
        if self.studio_shell.pipe_name.trim().is_empty() {
            self.studio_shell.onboarding.attached_hwnd = Some(hwnd);
            self.attached_client_title =
                format!("{exe} (hwnd=0x{hwnd:X}, pid={pid}, Observe / offline)");
            let msg = format!(
                "[Win32Attach] Selected hwnd=0x{hwnd:X} (pid={pid}) locally (no host pipe bound)"
            );
            self.client_state_log.push(msg.clone());
            return Ok(msg);
        }
        let cmd = format!(r#"{{"command":"connect","hwnd":{hwnd}}}"#);
        let raw =
            studio_shell::StudioShellState::send_pipe_command(&self.studio_shell.pipe_name, &cmd)?;
        self.studio_shell.last_pipe_response = Some(raw.clone());
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid connect response JSON: {e}"))?;
        if parsed.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            let reason = parsed
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("connect refused");
            self.client_state_log.push(format!(
                "[HostPipe] connect hwnd=0x{hwnd:X} failed: {reason}"
            ));
            return Err(format!("host refused connect: {reason}"));
        }
        self.studio_shell.onboarding.attached_hwnd = Some(hwnd);
        self.attached_client_title = format!("{exe} (hwnd=0x{hwnd:X}, pid={pid}, Observe / host)");
        let _ = self.refresh_arbiter_from_pipe();
        let msg = format!("[HostPipe] Connected RustJobDeckHost to hwnd=0x{hwnd:X} (pid={pid})");
        self.client_state_log.push(msg.clone());
        Ok(msg)
    }

    /// Detaches the selected window locally and sends `"disconnect"` when a host pipe is bound.
    pub fn disconnect_window_observe(&mut self) {
        self.studio_shell.onboarding.attached_hwnd = None;
        if !self.studio_shell.pipe_name.trim().is_empty() {
            match studio_shell::StudioShellState::send_pipe_command(
                &self.studio_shell.pipe_name,
                r#"{"command":"disconnect"}"#,
            ) {
                Ok(resp) => {
                    self.studio_shell.last_pipe_response = Some(resp);
                    let _ = self.refresh_arbiter_from_pipe();
                    self.client_state_log.push(
                        "[HostPipe] Disconnected target window on RustJobDeckHost".to_string(),
                    );
                }
                Err(err) => {
                    self.client_state_log
                        .push(format!("[HostPipe] disconnect failed: {err}"));
                }
            }
        }
        self.attached_client_title = "Observe / Disconnected".to_string();
    }

    /// Triggers unified `F12` Boss-Key atomic teardown (`PROP-GATE-SFW-01`) locally and dispatches
    /// `"boss-key-f12"` to `RustJobDeckHost` when `studio_shell.pipe_name` is bound (releasing any
    /// held OS input lease, scrubbing ephemeral rings, and reverting to `SfwStrict`).
    pub fn trigger_panic_stop_f12(&mut self) {
        self.is_running = false;
        if self.studio_shell.pipe_name.trim().is_empty() {
            self.client_state_log.push(
                "[Safety] F12 Boss-Key latched locally (no host pipe configured)".to_string(),
            );
            return;
        }
        match studio_shell::StudioShellState::send_pipe_command(
            &self.studio_shell.pipe_name,
            r#"{"command":"boss-key-f12"}"#,
        ) {
            Ok(resp) => {
                self.studio_shell.last_pipe_response = Some(resp);
                self.host_ll_hook_status = None;
                if let Some(ref mut st) = self.host_live_status {
                    st.stopped = true;
                    st.paused = true;
                    st.lease_owner = None;
                }
                self.client_state_log.push(
                    "[Safety] Dispatched F12 Boss-Key teardown & lease release to RustJobDeckHost"
                        .to_string(),
                );
            }
            Err(err) => {
                self.client_state_log
                    .push(format!("[Safety] Pipe boss-key-f12 dispatch failed: {err}"));
            }
        }
    }
}

/// Native pane rendering for the Studio workspace.
pub struct IdeBehavior<'a> {
    pub state: &'a mut IdeState,
}

impl<'a> Behavior<IdePane> for IdeBehavior<'a> {
    fn pane_ui(&mut self, ui: &mut egui::Ui, _tile_id: TileId, pane: &mut IdePane) -> UiResponse {
        match pane {
            IdePane::Operations => self.state.operations.render(ui),
            IdePane::RoundTable => self.state.round_table.render(ui),
            IdePane::GameSwitcher => {
                ui.heading("Activity & Client Workspace");
                ui.label(format!(
                    "Target Status: {}",
                    self.state.attached_client_title
                ));
                ui.horizontal(|ui| {
                    ui.label("Process Image:");
                    ui.text_edit_singleline(&mut self.state.target_exe_query);
                    if ui.button("Probe Windows (Observe)").clicked() {
                        let exe = self.state.target_exe_query.clone();
                        let _ = self.state.probe_client_windows_for_image(&exe);
                    }
                    if ui.button("Refresh Workspaces").clicked() {
                        self.state.refresh_workspaces(Path::new("games"));
                    }
                    if self.state.studio_shell.onboarding.attached_hwnd.is_some()
                        && ui.button("Disconnect").clicked()
                    {
                        self.state.disconnect_window_observe();
                    }
                });
                let probed = self.state.probed_windows.clone();
                if !probed.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Probed Windows:");
                        for (hwnd, pid) in probed {
                            let is_attached =
                                self.state.studio_shell.onboarding.attached_hwnd == Some(hwnd);
                            let label = if is_attached {
                                format!("● Attach 0x{hwnd:X} (pid {pid})")
                            } else {
                                format!("Attach 0x{hwnd:X} (pid {pid})")
                            };
                            if ui.button(label).clicked() {
                                let _ = self.state.attach_probed_window_observe(hwnd, pid);
                            }
                        }
                    });
                }
                ui.separator();
                ui.label("Discovered Game Workspaces (games/*/manifest.json + Host Pipe):");
                let slugs = self.state.discovered_workspaces.clone();
                if slugs.is_empty() {
                    ui.label("No local workspaces discovered yet.");
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for slug in slugs {
                            let active = self.state.studio_shell.active_workspace.as_deref()
                                == Some(slug.as_str());
                            let label = if active {
                                format!("● {slug}")
                            } else {
                                slug.clone()
                            };
                            if ui.button(label).clicked() {
                                self.state.select_workspace_live_or_local(&slug);
                            }
                        }
                    });
                }
                ui.separator();
                ui.label("Workspace & Pipe Activity Log:");
                for line in self.state.client_state_log.iter().rev().take(6) {
                    ui.label(line);
                }
            }
            IdePane::StudioWorkbench => {
                if self
                    .state
                    .studio_shell
                    .host_data_root_input
                    .trim()
                    .is_empty()
                    && !self.state.native_data_root.trim().is_empty()
                {
                    self.state.studio_shell.host_data_root_input =
                        self.state.native_data_root.clone();
                }
                self.state.studio_shell.render_studio_shell(ui);
                if !self
                    .state
                    .studio_shell
                    .host_data_root_input
                    .trim()
                    .is_empty()
                    && self.state.native_data_root.trim().is_empty()
                {
                    self.state.native_data_root =
                        self.state.studio_shell.host_data_root_input.clone();
                }
            }
            IdePane::DuelCircle => {
                ui.heading(format!("Duel Circle: {}", self.state.active_deck.name));
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Loop Count: {:?}",
                        self.state.active_deck.loop_count
                    ));
                    ui.separator();
                    if ui.button("Save Deck (.toml)").clicked() {
                        let path = "HalfangFarmingDeck.toml";
                        if let Err(e) = self.state.save_deck_to_toml(path) {
                            self.state
                                .client_state_log
                                .push(format!("[Error] Save failed: {}", e));
                        } else {
                            self.state
                                .client_state_log
                                .push(format!("[Spellbook] Saved active deck to {}", path));
                        }
                    }
                });
                ui.separator();

                // Interactive Duel Circle Combat Arena
                let avail_rect = ui.available_rect_before_wrap();
                if avail_rect.height() > 220.0 {
                    let arena_h = (avail_rect.height() - 110.0).max(220.0);
                    let arena_rect = egui::Rect::from_min_size(
                        avail_rect.min,
                        egui::vec2(avail_rect.width(), arena_h),
                    );
                    let duel_res =
                        DuelCirclePainter::paint(ui, &mut self.state.duel_circle_arena, arena_rect);
                    if let Some(card_idx) = duel_res.card_clicked_index {
                        self.state
                            .client_state_log
                            .push(format!("[DuelCircle] Selected hand card slot {}", card_idx));
                    }
                    if let Some(ped_idx) = duel_res.pedestal_clicked_index {
                        self.state
                            .client_state_log
                            .push(format!("[DuelCircle] Targeted pedestal {}", ped_idx));
                    }
                    if duel_res.pass_clicked {
                        self.state
                            .client_state_log
                            .push("[DuelCircle] Pass turn committed".to_string());
                    }
                    if duel_res.flee_clicked {
                        self.state
                            .client_state_log
                            .push("[DuelCircle] Flee combat requested".to_string());
                    }
                    ui.allocate_rect(arena_rect, egui::Sense::hover());
                }

                ui.add_space(4.0);
                CombatQueueSequencer::render_queue_controls(ui, &mut self.state.duel_circle_arena);

                ui.separator();
                ui.label("Active Deck Queue (MCP & Macro Cards):");
                let mut card_to_select = None;
                for (idx, card) in self.state.active_deck.cards.iter().enumerate() {
                    let color = SpiralTheme::school_color(card.school);
                    let payload_badge = match &card.payload {
                        CardPayload::McpFunction { tool_name, .. } => {
                            format!("[MCP: {}]", tool_name)
                        }
                        CardPayload::InputSequence(_) => "[Input Seq]".to_string(),
                        CardPayload::VisionWait { .. } => "[Vision Wait]".to_string(),
                        CardPayload::RegionCheck { .. } => "[Region Check]".to_string(),
                        CardPayload::SubDeck { .. } => "[SubDeck]".to_string(),
                        CardPayload::LegacyExternal { .. } => "[Legacy External]".to_string(),
                    };
                    let card_btn = ui.colored_label(
                        color,
                        format!(
                            "{}. [{:?}] {} {} (Pip: {})",
                            idx + 1,
                            card.school,
                            card.name,
                            payload_badge,
                            card.pip_cost
                        ),
                    );
                    if card_btn.clicked() {
                        card_to_select = Some(card.id);
                    }
                }
                if let Some(id) = card_to_select {
                    self.state.selected_card_id = Some(id);
                    self.state.selected_card_string_id = Some(id.to_string());
                }
            }
            IdePane::SpellbookLibrary => {
                ui.heading("Spellbook Library & Folio Controller");
                ui.separator();

                // Interactive W101 Spellbook Folio Overlay
                let avail_rect = ui.available_rect_before_wrap();
                if avail_rect.height() > 220.0 {
                    let folio_height = (avail_rect.height() - 110.0).max(200.0);
                    let folio_rect = egui::Rect::from_min_size(
                        avail_rect.min,
                        egui::vec2(avail_rect.width(), folio_height),
                    );
                    let folio_res = SpellbookPainter::paint_folio(
                        ui,
                        &mut self.state.spellbook_folio,
                        folio_rect,
                    );
                    if let Some(card_id) = folio_res.selected_card_id {
                        self.state.selected_card_string_id = Some(card_id.clone());
                        if let Ok(uuid) = uuid::Uuid::parse_str(&card_id) {
                            self.state.selected_card_id = Some(uuid);
                        }
                    }
                    ui.allocate_rect(folio_rect, egui::Sense::hover());
                }

                ui.separator();
                ui.label("Available Macro & MCP Cards:");
                let mut card_to_add = None;
                for card in &self.state.card_library {
                    let color = SpiralTheme::school_color(card.school);
                    ui.horizontal(|ui| {
                        ui.colored_label(color, format!("[{:?}] {}", card.school, card.name));
                        if ui.button("+ Add to Deck").clicked() {
                            card_to_add = Some(card.clone());
                        }
                    });
                }
                if let Some(new_card) = card_to_add {
                    self.state.active_deck.cards.push(new_card);
                    self.state.spellbook_folio =
                        maelstrom_core::folio::SpellbookFolio::from_deck(&self.state.active_deck);
                }
            }
            IdePane::EnchantmentInspector => {
                ui.heading("Enchantment & Macro Inspector");
                ui.separator();

                let current_selected_string_id = self
                    .state
                    .selected_card_string_id
                    .clone()
                    .or_else(|| self.state.selected_card_id.map(|u| u.to_string()));

                if let Some(ref card_str_id) = current_selected_string_id {
                    let parsed_uuid = uuid::Uuid::parse_str(card_str_id).ok();

                    // 1. Render MacroCard properties if present in active_deck
                    if let Some(card) = self
                        .state
                        .active_deck
                        .cards
                        .iter_mut()
                        .find(|c| parsed_uuid.map_or(false, |u| c.id == u))
                    {
                        ui.label(format!("Card Name: {}", card.name));
                        ui.label(format!("School: {:?}", card.school));
                        ui.label(format!("Mode: {:?}", card.mode));
                        ui.label(format!("Pip Cost: {}", card.pip_cost));
                        ui.separator();
                        match &mut card.payload {
                            CardPayload::McpFunction {
                                tool_name,
                                arguments_json,
                            } => {
                                ui.label("Programmable MCP Tool Binding:");
                                ui.text_edit_singleline(tool_name);
                                ui.label("Arguments (JSON):");
                                ui.text_edit_singleline(arguments_json);
                            }
                            _ => {
                                ui.label(format!(
                                    "Payload Type: {:?}",
                                    std::mem::discriminant(&card.payload)
                                ));
                            }
                        }
                        ui.separator();
                        ui.label("Enchantment Modifiers:");
                        ui.add(
                            egui::Slider::new(&mut card.default_enchantment.repeat_count, 1..=10)
                                .text("Repeat Count"),
                        );
                        ui.add(
                            egui::Slider::new(&mut card.default_enchantment.pre_delay_ms, 0..=5000)
                                .text("Pre-delay (ms)"),
                        );
                        ui.add(
                            egui::Slider::new(
                                &mut card.default_enchantment.post_delay_ms,
                                0..=5000,
                            )
                            .text("Post-delay (ms)"),
                        );
                        ui.add(
                            egui::Slider::new(&mut card.default_enchantment.jitter_px, 0..=20)
                                .text("Click Jitter (px)"),
                        );
                    }

                    // 2. Render Studio 5000 Ladder Logic Inspector for the SpellbookCard
                    ui.add_space(8.0);
                    ui.separator();
                    if let Some(spell_card) = self
                        .state
                        .spellbook_folio
                        .cards
                        .iter_mut()
                        .find(|c| &c.id == card_str_id)
                    {
                        LadderLogicInspector::ui(ui, &mut self.state.ladder_inspector, spell_card);
                    } else if let Some(card) = self
                        .state
                        .active_deck
                        .cards
                        .iter()
                        .find(|c| parsed_uuid.map_or(false, |u| c.id == u))
                    {
                        let mut new_spell_card =
                            maelstrom_core::folio::SpellbookCard::from_macro_card(card);
                        LadderLogicInspector::ui(
                            ui,
                            &mut self.state.ladder_inspector,
                            &mut new_spell_card,
                        );
                        self.state.spellbook_folio.cards.push(new_spell_card);
                    } else {
                        ui.label("Card not found in Spellbook Folio or Active Deck.");
                    }
                } else {
                    ui.label(
                        "Click any card in the Duel Circle or Spellbook Library to inspect or enchant its properties and Studio 5000 Ladder Logic.",
                    );
                }
            }
            IdePane::ArbiterTelemetry => {
                self.state.telemetry_visible = true;
                ui.heading("Arbiter Telemetry & Native Host Bridge");
                ui.separator();
                ui.label(format!("Active Engine: {}", self.state.arbitration_mode));
                ui.label(format!(
                    "Vision Confidence: {:.2}",
                    self.state.confidence_score
                ));
                ui.separator();
                let ht = &self.state.studio_shell.health_telemetry;
                ui.heading("Host Self-Scaling & Runtime Health");
                ui.label(format!(
                    "Tier: {} ({} Hz) | GPU: {} (VRAM Cap: {} MiB)",
                    ht.resource_tier, ht.target_capture_hz, ht.gpu_name, ht.vram_budget_mib
                ));
                ui.label(format!(
                    "Anytime Slack: {} us | Late Discards: {} | Multi-View: {} | Drift: {}",
                    ht.tick_slack_us, ht.late_discards, ht.multiview_status, ht.drift_verdict
                ));
                ui.label(format!(
                    "Frame Pool: {} reuses | {} dropped | {} B high-water",
                    ht.pool_reuses, ht.pool_dropped_frames, ht.pool_high_water_bytes
                ));
                ui.separator();

                ui.label("Native host data folder (existing host; no auto-start):");
                ui.add_enabled(
                    !self.state.is_polling,
                    egui::TextEdit::singleline(&mut self.state.native_data_root),
                );
                // Native Host Connection & Real Facts display
                ui.heading("Native Deck Host Facts (Read-Only Bridge)");
                if self.state.native_host_state.connected {
                    ui.colored_label(
                        Color32::GREEN,
                        format!("STATUS: {}", self.state.native_host_state.status),
                    );
                } else {
                    ui.colored_label(
                        Color32::GRAY,
                        format!("STATUS: {}", self.state.native_host_state.status),
                    );
                }

                ui.horizontal(|ui| {
                    if self.state.is_polling {
                        if ui.button("Stop Polling Native Host").clicked() {
                            self.state.is_polling = false;
                        }
                    } else if ui
                        .add_enabled(
                            !self.state.native_data_root.trim().is_empty(),
                            egui::Button::new("Observe native host (once per second)"),
                        )
                        .clicked()
                    {
                        self.state.is_polling = true;
                    }
                    if ui
                        .add_enabled(
                            !self.state.native_data_root.trim().is_empty(),
                            egui::Button::new("Bind Host Data Root"),
                        )
                        .clicked()
                    {
                        let root = self.state.native_data_root.trim().to_string();
                        let _ = self.state.configure_host_data_root(Path::new(&root));
                    }
                });

                ui.separator();
                let host = &self.state.native_host_state;
                ui.label(format!(
                    "Wizard Name: {}",
                    host.wizard_name.as_deref().unwrap_or("Unknown / Absent")
                ));
                ui.label(format!(
                    "School: {}",
                    host.wizard_school.as_deref().unwrap_or("Unknown / Absent")
                ));
                ui.label(format!(
                    "Level: {}",
                    host.wizard_level
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "Unknown".into())
                ));
                ui.label(format!(
                    "Gold: {}",
                    host.gold
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "Unknown".into())
                ));
                ui.label(format!(
                    "Health: {} / {}",
                    host.health_current
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into()),
                    host.health_max
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into())
                ));
                ui.label(format!(
                    "Mana: {} / {}",
                    host.mana_current
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into()),
                    host.mana_max
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into())
                ));
                ui.label(format!(
                    "Energy: {} / {}",
                    host.energy_current
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into()),
                    host.energy_max
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into())
                ));

                if !host.unavailable_facts.is_empty() {
                    ui.label(format!(
                        "Explicitly Unavailable Facts ({}):",
                        host.unavailable_facts.len()
                    ));
                    for f in host.unavailable_facts.iter().take(3) {
                        ui.colored_label(Color32::from_rgb(0xD4, 0xAC, 0x0D), format!(" - {}", f));
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Sync RustJobDeckHost Pipe").clicked() {
                        match self.state.refresh_arbiter_from_pipe() {
                            Ok(st) => self.state.client_state_log.push(format!(
                                "[HostPipe] mode={} steps={} deck={}",
                                st.mode, st.steps_executed, st.deck_len
                            )),
                            Err(err) => self
                                .state
                                .client_state_log
                                .push(format!("[HostPipe] status error: {err}")),
                        }
                    }
                    let can_step = !self.state.studio_shell.pipe_name.trim().is_empty()
                        && !(self.state.studio_shell.pending_step_request_id.is_none()
                            && self
                                .state
                                .studio_shell
                                .pending_step_reconciliation_hold
                                .is_some());
                    let step_btn_label = if self
                        .state
                        .studio_shell
                        .pending_step_reconciliation_hold
                        .is_some()
                    {
                        "Re-check Held Step"
                    } else if self.state.studio_shell.pending_step_request_id.is_some() {
                        "Retry Pending Step"
                    } else {
                        "Step Host (Keyed)"
                    };
                    if ui
                        .add_enabled(can_step, egui::Button::new(step_btn_label))
                        .clicked()
                    {
                        if let Err(err) = self.state.step_host_pipe_once() {
                            self.state
                                .client_state_log
                                .push(format!("[HostPipe] keyed step error: {err}"));
                        }
                    }
                    if self
                        .state
                        .studio_shell
                        .pending_step_reconciliation_hold
                        .is_some()
                    {
                        if ui.button("Acknowledge Reconciliation").clicked() {
                            if let Err(err) = self.state.acknowledge_step_reconciliation_hold() {
                                self.state.client_state_log.push(format!(
                                    "[HostPipe] reconciliation acknowledge error: {err}"
                                ));
                            }
                        }
                    }
                    if ui.button("PANIC STOP / RELEASE LEASE (F12)").clicked() {
                        self.state.trigger_panic_stop_f12();
                    }
                    let can_reset_ll = !self.state.studio_shell.pipe_name.trim().is_empty()
                        && !self
                            .state
                            .host_live_status
                            .as_ref()
                            .is_some_and(|st| st.stopped);
                    if ui
                        .add_enabled(
                            can_reset_ll,
                            egui::Button::new("Clear Hard-Stop / Takeover Latch"),
                        )
                        .clicked()
                    {
                        let _ = self.state.reset_ll_hook_latches_from_pipe();
                    }
                });
                if let Some(ref hold) = self.state.studio_shell.pending_step_reconciliation_hold {
                    ui.colored_label(Color32::YELLOW, format!("Step Reconciliation Hold: {hold}"));
                } else if let Some(ref key) = self.state.studio_shell.pending_step_request_id {
                    ui.colored_label(
                        Color32::from_rgb(0x00, 0xE5, 0xFF),
                        format!("Pending Keyed Step: {key}"),
                    );
                }
                if let Some(ll) = self.state.host_ll_hook_status {
                    let ll_color = if !ll.hooks_attached {
                        Color32::GRAY
                    } else if ll.hard_stop {
                        Color32::RED
                    } else if ll.human_takeover {
                        Color32::YELLOW
                    } else {
                        Color32::GREEN
                    };
                    ui.colored_label(
                        ll_color,
                        format!(
                            "LL-Hook Latches: hooks={} | hard_stop={} | human_takeover={}",
                            if ll.hooks_attached {
                                "installed"
                            } else {
                                "NOT installed (Escape/takeover undetected)"
                            },
                            ll.hard_stop,
                            ll.human_takeover
                        ),
                    );
                } else {
                    ui.colored_label(Color32::GRAY, "LL-Hook Latches: unknown / not synced");
                }
                if let Some(ref live) = self.state.host_live_status {
                    let badge_color = if live.stopped || live.damaged_journal_count > 0 {
                        Color32::RED
                    } else if live.paused || live.reconciled_interrupted_count > 0 {
                        Color32::YELLOW
                    } else {
                        Color32::GREEN
                    };
                    ui.colored_label(
                        badge_color,
                        format!(
                            "RustJobDeckHost: mode={} | lease={:?} | paused={} | stopped={} | steps={} | interrupted={} | damaged={}",
                            live.mode,
                            live.lease_owner,
                            live.paused,
                            live.stopped,
                            live.steps_executed,
                            live.reconciled_interrupted_count,
                            live.damaged_journal_count
                        ),
                    );
                } else {
                    ui.colored_label(
                        Color32::GRAY,
                        "RustJobDeckHost Pipe: unbound (set Host Pipe in Maelstrom Studio pane)",
                    );
                }

                ui.separator();
                ui.heading("64×64 Patch-Aligned Multi-Radix Canvas (RO Truth / RW Proposals)");
                ui.horizontal(|ui| {
                    if ui.button("Sync Patch Canvas (Pipe)").clicked() {
                        self.state.studio_shell.dispatch_pipe_action(
                            r#"{"command":"multi-radix-canvas","vlm_wake_threshold":4}"#,
                        );
                        let next_tick = self.state.multi_radix_preview.tick_seq().saturating_add(1);
                        let lease_bit = u16::from(
                            self.state
                                .host_live_status
                                .as_ref()
                                .is_some_and(|s| s.lease_owner.is_some()),
                        );
                        let mut writer = self.state.multi_radix_preview.truth_writer();
                        writer.begin_tick(next_tick);
                        writer.write_ro_cell(0, 0, lease_bit);
                    }
                    let haar = maelstrom_core::multi_radix_frame::compute_haar_wavelet_energy_64x64(
                        self.state.multi_radix_preview.ro_cells(),
                        64,
                    );
                    ui.label(format!(
                        "Tick={} | DirtyRO={} | RwMask=0x{:X} | HaarPeakTile={}",
                        self.state.multi_radix_preview.tick_seq(),
                        self.state.multi_radix_preview.popcnt_dirty_ro_cells(),
                        self.state.multi_radix_preview.rw_dirty_mask(),
                        haar.peak_tile_index,
                    ));
                });
                let cell_px = 3.0_f32;
                let side_px = 64.0_f32 * cell_px;
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(side_px, side_px), egui::Sense::hover());
                if ui.is_rect_visible(rect) {
                    let painter = ui.painter_at(rect);
                    let rw_mask = self.state.multi_radix_preview.rw_dirty_mask();
                    for gy in 0..maelstrom_core::multi_radix_frame::GRID_SIDE {
                        let zone =
                            maelstrom_core::multi_radix_frame::SpatialCanvasZone::from_row(gy);
                        for gx in 0..maelstrom_core::multi_radix_frame::GRID_SIDE {
                            let word = self.state.multi_radix_preview.ro_cells()[gy * 64 + gx];
                            let rw_pending = gy == 63 && (rw_mask & (1u64 << gx)) != 0;
                            let color = if rw_pending {
                                Color32::from_rgb(0xF3, 0x9C, 0x12)
                            } else if self.state.multi_radix_preview.is_ro_cell_dirty(gx, gy) {
                                Color32::from_rgb(0x00, 0xE5, 0xFF)
                            } else if word != 0 {
                                match maelstrom_core::multi_radix_frame::Trit::from_bits2(word) {
                                    maelstrom_core::multi_radix_frame::Trit::Neg => {
                                        Color32::from_rgb(0xE7, 0x4C, 0x3C)
                                    }
                                    maelstrom_core::multi_radix_frame::Trit::Pos => {
                                        Color32::from_rgb(0x2E, 0xCC, 0x71)
                                    }
                                    maelstrom_core::multi_radix_frame::Trit::Zero => {
                                        Color32::from_rgb(0x5D, 0x6D, 0x7E)
                                    }
                                }
                            } else {
                                match zone {
                                    maelstrom_core::multi_radix_frame::SpatialCanvasZone::HypervisorAndLease => Color32::from_rgb(0x10, 0x16, 0x22),
                                    maelstrom_core::multi_radix_frame::SpatialCanvasZone::NavigationAndCostmap => Color32::from_rgb(0x12, 0x1E, 0x1A),
                                    maelstrom_core::multi_radix_frame::SpatialCanvasZone::SensorsAndMcpQueues => Color32::from_rgb(0x16, 0x16, 0x26),
                                    maelstrom_core::multi_radix_frame::SpatialCanvasZone::PlcAndCandidateProposals => Color32::from_rgb(0x1E, 0x16, 0x1E),
                                }
                            };
                            let min = egui::pos2(
                                rect.min.x + (gx as f32) * cell_px,
                                rect.min.y + (gy as f32) * cell_px,
                            );
                            let max = egui::pos2(min.x + cell_px, min.y + cell_px);
                            painter.rect_filled(egui::Rect::from_min_max(min, max), 0.0, color);
                        }
                    }
                }
            }
        }
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &IdePane) -> WidgetText {
        WidgetText::from(pane.to_string())
    }
}

/// Decodes the 128 px PNG rendition from the shared Maelstrom application icon.
pub fn application_icon() -> Option<egui::IconData> {
    let ico = include_bytes!("../../../ProjectMaelstrom/ProjectMaelstrom/Resources/AppIcon.ico");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    for entry in ico.get(6..6 + count * 16)?.chunks_exact(16) {
        if entry[0] == 128 && entry[1] == 128 {
            let size = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
            let start = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
            return eframe::icon_data::from_png_bytes(ico.get(start..start.checked_add(size)?)?)
                .ok();
        }
    }
    None
}

/// The main application structure implementing eframe::App.
pub struct MaelstromIdeApp {
    pub config: IdeWorkspaceConfig,
    pub state: IdeState,
    pub tree: Tree<IdePane>,
    native_poll: NativePoll,
    brand_texture: Option<egui::TextureHandle>,
}

impl MaelstromIdeApp {
    /// Create a new instance with default configuration and UI layout.
    pub fn new() -> Self {
        let config = IdeWorkspaceConfig::default();
        let mut state = IdeState::default();
        let caps = maelstrom_platform::client_memory::OsPerceptionCapabilities::current();
        state.studio_shell.os_capabilities_line = format!(
            "Native OS: WGC={} OCR={} WASAPI={} SendInput={} OsLease={} RPM={}",
            caps.winrt_wgc_wired,
            caps.winrt_ocr_wired,
            caps.wasapi_process_loopback_wired,
            caps.send_input_scancode,
            caps.os_input_lease,
            caps.read_process_memory
        );
        state.studio_shell.pipe_name =
            maelstrom_platform::deck_pipe_server::pipe_name_for_root(Path::new("."));
        let panes = vec![
            IdePane::GameSwitcher,
            IdePane::StudioWorkbench,
            IdePane::Operations,
            IdePane::RoundTable,
            IdePane::DuelCircle,
            IdePane::SpellbookLibrary,
            IdePane::EnchantmentInspector,
            IdePane::ArbiterTelemetry,
        ];
        let tree = Tree::new_tabs(egui::Id::new("ide_tree"), panes);
        Self {
            config,
            state,
            tree,
            native_poll: NativePoll::default(),
            brand_texture: None,
        }
    }

    /// Configure offline Operations inputs selected by the application bootstrap.
    pub fn configure_operations(
        &mut self,
        roots: Vec<std::path::PathBuf>,
        report_file: Option<std::path::PathBuf>,
        executor: OperationsExecutor,
    ) {
        self.state.operations = operations::View::new(roots, report_file, Some(executor));
    }

    /// Inject the local discussion endpoint, worker execution and monotonic clock.
    pub fn configure_round_table(
        &mut self,
        endpoint: Option<String>,
        executor: round_table::Execute,
        clock: fn() -> Instant,
    ) {
        self.state.round_table.configure(endpoint, executor, clock);
    }

    /// Create a new instance bound to `data_root`, loading any persisted pending step key
    /// or reconciliation hold from `<data_root>/studio-pending-step.toml`.
    pub fn with_data_root(data_root: &Path) -> Self {
        let mut app = Self::new();
        let _ = app.state.configure_host_data_root(data_root);
        app
    }

    /// Runs only the read-only host observer. Hiding the pane cancels its request.
    fn update_native_observation(&mut self, now: Instant) {
        if !self.state.telemetry_visible {
            self.state.is_polling = false;
        }
        let active = self.state.is_polling;
        let result = self
            .native_poll
            .tick(active, self.state.native_data_root.trim().into(), now);
        if !active {
            if self.state.last_poll_time.is_some()
                || self.state.native_host_state.connected
                || self.state.native_host_state.status.is_empty()
            {
                self.state.native_host_state = NativeHostState {
                    status: "Observation stopped".into(),
                    ..Default::default()
                };
            }
            self.state.last_poll_time = None;
            return;
        }
        if self.state.last_poll_time.is_some_and(|last| {
            now.duration_since(last) >= Duration::from_secs(2)
                || !self
                    .state
                    .native_host_state
                    .observation_is_fresh(SystemTime::now())
        }) {
            self.state.native_host_state = NativeHostState {
                status: "Observation expired; awaiting refresh".into(),
                ..Default::default()
            };
        }
        if let Some(result) = result {
            match result {
                Ok(state) => {
                    if !state.connected {
                        self.state.is_polling = false;
                    }
                    self.state.ingest_native_snapshot(state);
                }
                Err(error) => {
                    self.state.is_polling = false;
                    self.state.native_host_state = NativeHostState {
                        status: format!("Observation unavailable: {error}"),
                        ..Default::default()
                    };
                    self.state.last_poll_time = None;
                }
            }
        }
    }

    /// Apply the Spiral Spellbook visual theme.
    pub fn apply_theme(ctx: &Context) {
        SpiralTheme::apply(ctx);
    }

    /// Wire cross-crate runners and controllers into the UI state
    pub fn wire_runtime(&mut self, window_tracker: &dyn maelstrom_platform::WindowTracker) {
        if let Ok(hwnd) = window_tracker.find_window("WizardGraphicalClient") {
            self.state.attached_client_title =
                format!("WizardGraphicalClient.exe (HWND: 0x{:08X})", hwnd);
        }
    }
}

impl Default for MaelstromIdeApp {
    fn default() -> Self {
        Self::new()
    }
}

impl App for MaelstromIdeApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        Self::apply_theme(ctx);
        TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.brand_texture.is_none() {
                    if let Some(icon) = application_icon() {
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [icon.width as usize, icon.height as usize],
                            &icon.rgba,
                        );
                        self.brand_texture =
                            Some(ctx.load_texture("maelstrom-brand", image, Default::default()));
                    }
                }
                if let Some(texture) = &self.brand_texture {
                    ui.image((texture.id(), egui::vec2(30.0, 30.0)));
                }
                ui.strong("Maelstrom Studio");
                ui.label(&self.config.profile);
                ui.separator();
                ui.label(format!("Active Deck: {}", self.state.active_deck.name));
            });
        });
        self.state.telemetry_visible = false;
        CentralPanel::default().show(ctx, |ui| {
            let mut behavior = IdeBehavior {
                state: &mut self.state,
            };
            self.tree.ui(&mut behavior, ui);
        });
        self.update_native_observation(Instant::now());
        if self.state.is_polling {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

/// Initialize the IDE workspace and return the configuration.
pub fn initialize_workspace() -> IdeWorkspaceConfig {
    println!("[Maelstrom-IDE] Initializing Arcane Spellbook IDE workspace...");
    IdeWorkspaceConfig::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ide_workspace_initialization() {
        let config = initialize_workspace();
        assert_eq!(config.theme, "spiral_spellbook");
        assert_eq!(config.profile, "Wizard101.toml");
    }

    #[test]
    fn test_ide_app_construction() {
        let app = MaelstromIdeApp::new();
        let expected = [
            IdePane::GameSwitcher,
            IdePane::StudioWorkbench,
            IdePane::Operations,
            IdePane::RoundTable,
            IdePane::DuelCircle,
            IdePane::SpellbookLibrary,
            IdePane::EnchantmentInspector,
            IdePane::ArbiterTelemetry,
        ];
        let actual: Vec<_> = app
            .tree
            .tiles
            .iter()
            .filter_map(|(_, tile)| {
                if let egui_tiles::Tile::Pane(pane) = tile {
                    Some(pane)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(actual.len(), expected.len());
        for pane in &expected {
            assert_eq!(
                actual.iter().filter(|actual| **actual == pane).count(),
                1,
                "pane {pane:?} must appear exactly once"
            );
        }
        assert_eq!(app.config.theme, "spiral_spellbook");
        assert_eq!(app.state.active_deck.name, "Halfang Farming Deck");
        assert_eq!(app.state.active_deck.cards.len(), 5);
    }

    #[test]
    fn test_deck_toml_save_and_load_roundtrip() {
        let mut app = MaelstromIdeApp::new();
        let temp_dir = std::env::temp_dir();
        let file_path = temp_dir.join("test_deck_roundtrip.toml");

        app.state.active_deck.name = "Roundtrip Test Deck".to_string();
        app.state
            .save_deck_to_toml(&file_path)
            .expect("Failed to save toml deck");

        let mut app2 = MaelstromIdeApp::new();
        app2.state
            .load_deck_from_toml(&file_path)
            .expect("Failed to load toml deck");

        assert_eq!(app2.state.active_deck.name, "Roundtrip Test Deck");
        assert_eq!(
            app2.state.active_deck.cards.len(),
            app.state.active_deck.cards.len()
        );

        let _ = std::fs::remove_file(file_path);
    }

    #[test]
    fn test_ide_native_host_state_ingestion() {
        let mut app = MaelstromIdeApp::new();
        let state = NativeHostState {
            connected: true,
            status: "Connected (Unknown Idle)".into(),
            wizard_name: Some("Fixture Wizard".into()),
            wizard_school: Some("Storm".into()),
            wizard_level: Some(160),
            ..Default::default()
        };
        app.state.ingest_native_snapshot(state.clone());
        assert_eq!(app.state.native_host_state, state);
        assert!(app.state.last_poll_time.is_some());
    }

    #[test]
    fn hidden_observer_clears_values_and_stops() {
        let mut app = MaelstromIdeApp::new();
        app.state.is_polling = true;
        app.state.native_host_state.connected = true;
        app.state.native_host_state.health_max = Some(100);
        app.update_native_observation(Instant::now());
        assert!(!app.state.is_polling);
        assert_eq!(app.state.native_host_state.health_max, None);
        assert!(!app.state.native_host_state.connected);
    }

    #[test]
    fn observation_is_off_by_default_and_requires_explicit_root() {
        let app = MaelstromIdeApp::new();
        assert!(!app.state.is_polling);
        assert!(app.state.native_data_root.is_empty());
    }

    #[test]
    fn test_ide_duel_circle_arena_state() {
        let app = MaelstromIdeApp::new();
        assert_eq!(app.state.duel_circle_arena.round, 1);
        assert_eq!(app.state.duel_circle_arena.enemies.len(), 2);
        assert_eq!(app.state.duel_circle_arena.allies.len(), 1);
        assert_eq!(app.state.duel_circle_arena.hand_cards.len(), 4);
    }

    #[test]
    fn test_ide_ladder_logic_inspector_integration() {
        let mut app = MaelstromIdeApp::new();
        assert_eq!(app.state.spellbook_folio.cards.len(), 5);
        let first_card_id = app.state.spellbook_folio.cards[0].id.clone();

        app.state.selected_card_string_id = Some(first_card_id.clone());
        assert!(app
            .state
            .ladder_inspector
            .simulated_tags
            .contains_key("target.foreground"));

        let card = app
            .state
            .spellbook_folio
            .cards
            .iter_mut()
            .find(|c| c.id == first_card_id)
            .expect("first card exists");

        // Verify default safety rung was initialized
        assert!(!card.ladder_rungs.is_empty());
        assert_eq!(card.ladder_rungs[0].contacts.len(), 2);
        assert_eq!(card.ladder_rungs[0].coils.len(), 1);

        // Run scan cycle through inspector state
        let results = card.scan_ladder_logic(&mut app.state.ladder_inspector.simulated_tags, 50.0);
        assert_eq!(results.len(), 1);
        assert!(results[0].energized);
    }

    #[test]
    fn test_ide_combat_queue_sequencer_integration() {
        let mut app = MaelstromIdeApp::new();
        assert_eq!(app.state.duel_circle_arena.round, 1);
        assert!(app.state.duel_circle_arena.committed_action.is_none());

        // Queue card cast from slot 0 to enemy pedestal 0
        let res = CombatQueueSequencer::queue_card_cast(&mut app.state.duel_circle_arena, 0, 0);
        assert!(res.is_ok());
        assert!(app.state.duel_circle_arena.committed_action.is_some());
        assert_eq!(app.state.duel_circle_arena.targeted_pedestal, Some(0));

        // Resolve turn
        let receipt = CombatQueueSequencer::resolve_round(&mut app.state.duel_circle_arena)
            .expect("turn resolution produces receipt");
        assert_eq!(receipt.round, 1);
        assert_eq!(app.state.duel_circle_arena.round, 2);
        assert_eq!(app.state.duel_circle_arena.action_history.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn game_switcher_and_arbiter_panes_sync_with_live_rust_job_deck_host_pipe() {
        use maelstrom_platform::deck_pipe_server::RustJobDeckHost;
        use std::thread;

        let tmp = std::env::temp_dir().join(format!("maelstrom-ide-panes-{}", std::process::id()));
        let games_dir = tmp.join("games");
        let _ = std::fs::create_dir_all(games_dir.join("minecraft"));
        std::fs::write(
            games_dir.join("minecraft").join("manifest.json"),
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0"}"#,
        )
        .expect("write manifest");

        let pipe = format!(r"\\.\pipe\maelstrom-ide-panes-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();
        let server_games = games_dir.clone();

        // Run the persistent named-pipe server loop on an 8 MiB stack thread until F12 stops it.
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let (hook_tx, hook_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut host =
                    RustJobDeckHost::open(&server_dir, Some(server_games), None, 50).expect("open");
                let _ = hook_tx.send(host.ll_hook_state());
                let _ = ready_tx.send(());
                maelstrom_platform::deck_pipe_server::serve_named_pipe_loop(
                    &server_pipe,
                    None,
                    &mut host,
                )
                .expect("serve_named_pipe_loop");
                assert!(host.is_stopped());
            })
            .expect("spawn server");
        let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(5));
        let ll_state = hook_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("ll_hook_state");

        let mut app = MaelstromIdeApp::new();
        app.state.refresh_workspaces(&games_dir);
        assert!(app
            .state
            .discovered_workspaces
            .contains(&"minecraft".to_string()));
        app.state.studio_shell.pipe_name = pipe;

        for _ in 0..25 {
            app.state.select_workspace_live_or_local("minecraft");
            if app.state.host_live_status.is_some() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        let st = app
            .state
            .host_live_status
            .clone()
            .expect("live host status");
        assert_eq!(st.selected_workspace.as_deref(), Some("minecraft"));
        assert!(!st.stopped);

        // Simulate Escape hard-stop + human takeover on host -> Studio observes both latches,
        // then explicit operator ll-hook-reset clears and verifies them.
        use std::sync::atomic::Ordering;
        ll_state.hard_stop.store(true, Ordering::Release);
        ll_state.human_takeover.store(true, Ordering::Release);
        let latched = app
            .state
            .refresh_ll_hook_status_from_pipe()
            .expect("ll-hook-status");
        assert!(latched.hard_stop);
        assert!(latched.human_takeover);

        let cleared = app
            .state
            .reset_ll_hook_latches_from_pipe()
            .expect("explicit ll-hook-reset clears latches");
        assert!(!cleared.hard_stop);
        assert!(!cleared.human_takeover);
        assert!(!ll_state.hard_stop.load(Ordering::Acquire));
        assert!(!ll_state.human_takeover.load(Ordering::Acquire));

        app.state.trigger_panic_stop_f12();
        assert!(app.state.host_live_status.as_ref().unwrap().stopped);

        handle.join().unwrap();

        // With the host gone, a failed query drops the last latch reading.
        app.state.host_ll_hook_status = Some(cleared);
        assert!(app.state.refresh_ll_hook_status_from_pipe().is_err());
        assert!(app.state.host_ll_hook_status.is_none());

        // Fail-closed parser checks for stopped-latch-active and malformed responses.
        let refused = maelstrom_platform::deck_pipe_server::parse_ll_hook_reset_response(
            r#"{"ok":false,"error":"stopped-latch-active"}"#,
        );
        assert_eq!(refused, Err("stopped-latch-active".to_string()));
        assert!(
            maelstrom_platform::deck_pipe_server::parse_ll_hook_status_response(r#"{"ok":true}"#)
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn studio_shell_retains_stable_step_request_id_across_transport_retries_and_reconciliation() {
        use maelstrom_platform::deck_pipe_server::{KeyedStepOutcome, RustJobDeckHost};

        let tmp =
            std::env::temp_dir().join(format!("maelstrom_ide_keyed_step_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut host = RustJobDeckHost::open(&tmp, None, None, 100).expect("open host");
        let mut shell = studio_shell::StudioShellState::default();

        // 1. Attempt 1 executes on host, but transport drops reply -> TransportUnconfirmed retains key.
        let mut seen_payloads = Vec::new();
        let unconfirmed = shell
            .step_with_stable_key(1, |payload| {
                seen_payloads.push(payload.to_string());
                let _ = host.handle_command(payload, 101);
                Err("simulated-dropped-reply".into())
            })
            .expect("unconfirmed result");
        let first_key = shell.pending_step_request_id.clone().expect("retained key");
        assert!(matches!(
            unconfirmed,
            KeyedStepOutcome::TransportUnconfirmed {
                ref request_id,
                attempts: 1,
                ..
            } if *request_id == first_key
        ));

        // 2. Retry reuses the EXACT same key, receives `replayed: true` (`step-1`),
        //    clears pending key, and leaves `steps_executed == 1`.
        let replayed = shell
            .step_with_stable_key(2, |payload| {
                seen_payloads.push(payload.to_string());
                Ok(host.handle_command(payload, 102))
            })
            .expect("replayed result");
        assert_eq!(
            replayed,
            KeyedStepOutcome::Completed {
                operation_id: "step-1".into(),
                request_id: first_key.clone(),
                state: "succeeded".into(),
                replayed: true,
            }
        );
        assert_eq!(seen_payloads[0], seen_payloads[1]);
        assert!(shell.pending_step_request_id.is_none());

        // 3. ReconciliationRequired must also retain the pending key (never minting a fresh key).
        let recon = shell
            .step_with_stable_key(3, |_| {
                Ok(r#"{"ok":false,"reconciliation_required":true,"operation_id":"step-2","state":"interrupted","error":"reconciliation-required: verify effect"}"#.into())
            })
            .expect("recon outcome");
        let held_key = shell.pending_step_request_id.clone().expect("held key");
        assert_ne!(held_key, first_key);
        assert!(matches!(
            recon,
            KeyedStepOutcome::ReconciliationRequired {
                ref request_id,
                ..
            } if *request_id == held_key
        ));

        // 4. A restarted Studio against the same host runs a new step, not an old key's replay.
        let mut restarted = studio_shell::StudioShellState::default();
        let fresh = restarted
            .step_with_stable_key(1, |payload| Ok(host.handle_command(payload, 103)))
            .expect("fresh step");
        assert!(
            matches!(
                fresh,
                KeyedStepOutcome::Completed {
                    replayed: false,
                    ..
                }
            ),
            "{fresh:?}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_refused_retry_of_an_unconfirmed_step_keeps_its_key() {
        let refuse = |_: &str| Ok(r#"{"ok":false,"error":"host-paused-or-stopped"}"#.to_string());
        let mut shell = studio_shell::StudioShellState::default();
        shell
            .step_with_stable_key(1, |_| Err("lost".into()))
            .expect("unconfirmed");
        let key = shell.pending_step_request_id.clone().expect("key");
        shell.step_with_stable_key(1, refuse).expect("refused");
        assert_eq!(shell.pending_step_request_id, Some(key));
        assert!(shell.pending_step_reconciliation_hold.is_some());

        // A first send that is refused outright leaves nothing to reconcile.
        shell
            .acknowledge_step_reconciliation()
            .expect("acknowledge");
        shell.step_with_stable_key(1, refuse).expect("refused");
        assert!(shell.pending_step_request_id.is_none());
        assert!(shell.pending_step_reconciliation_hold.is_none());
    }

    #[test]
    fn studio_persists_pending_step_key_across_restart_and_enforces_reconciliation_acknowledgement()
    {
        use maelstrom_platform::deck_pipe_server::{KeyedStepOutcome, RustJobDeckHost};

        let tmp = std::env::temp_dir().join(format!(
            "maelstrom_ide_durable_step_key_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let journal = tmp.join("studio-pending-step.toml");
        let mut host = RustJobDeckHost::open(&tmp, None, None, 100).expect("open host");

        // 1. First Studio session sends step, host executes `step-1`, transport drops reply,
        //    and Studio exits (drops) without ever receiving confirmation.
        let lost_key = {
            let mut shell1 = studio_shell::StudioShellState::default();
            shell1.pipe_name = maelstrom_platform::deck_pipe_server::pipe_name_for_root(&tmp);
            assert_eq!(shell1.bind_pending_step_journal(&journal).unwrap(), None);

            let out = shell1
                .step_with_stable_key(1, |payload| {
                    // Journal MUST already exist on disk BEFORE send completes.
                    assert!(journal.is_file(), "pending key must persist before send");
                    let _ = host.handle_command(payload, 101);
                    Err("simulated-studio-crash-after-send".into())
                })
                .expect("unconfirmed outcome");
            assert!(matches!(
                out,
                KeyedStepOutcome::TransportUnconfirmed { attempts: 1, .. }
            ));
            shell1.pending_step_request_id.clone().expect("pending key")
        };
        assert!(
            journal.is_file(),
            "pending key must remain on disk across exit"
        );

        // 2. Restarted Studio bound to the same data root reloads the EXACT pending key,
        //    recovers `step-1` with `replayed: true` (no duplicate `step-2`), and removes journal.
        {
            let mut shell2 = studio_shell::StudioShellState::default();
            shell2.pipe_name = maelstrom_platform::deck_pipe_server::pipe_name_for_root(&tmp);
            assert_eq!(
                shell2.bind_pending_step_journal(&journal).unwrap(),
                Some(lost_key.clone())
            );
            // Editing pipe_name mid-flight must fail closed instead of sending host A's pending key to host B.
            let orig_pipe = shell2.pipe_name.clone();
            shell2.pipe_name = r"\\.\pipe\maelstrom-deck-other".to_string();
            assert!(shell2
                .step_with_stable_key(1, |_| panic!("must not send to mismatched pipe"))
                .is_err());
            shell2.pipe_name = orig_pipe;
            let recovered = shell2
                .step_with_stable_key(2, |payload| Ok(host.handle_command(payload, 102)))
                .expect("recovered outcome");
            assert_eq!(
                recovered,
                KeyedStepOutcome::Completed {
                    operation_id: "step-1".into(),
                    request_id: lost_key.clone(),
                    state: "succeeded".into(),
                    replayed: true,
                }
            );
            assert!(shell2.pending_step_request_id.is_none());
            assert!(
                !journal.exists(),
                "completed step must remove durable pending key journal"
            );
            assert!(
                !tmp.join("operations/step-2/journal.jsonl").exists(),
                "restarted recovery must not execute step-2"
            );
        }

        // 3. ReconciliationRequired hold persists across Studio restart; re-checking keeps the
        //    same key without allocating a fresh one until operator explicitly acknowledges.
        let held_key = {
            let mut shell3 = studio_shell::StudioShellState::default();
            shell3.pipe_name = maelstrom_platform::deck_pipe_server::pipe_name_for_root(&tmp);
            shell3.bind_pending_step_journal(&journal).unwrap();
            let recon = shell3
                .step_with_stable_key(1, |_| {
                    Ok(r#"{"ok":false,"reconciliation_required":true,"operation_id":"step-2","state":"interrupted","error":"reconciliation-required: verify effect"}"#.into())
                })
                .expect("recon outcome");
            assert!(matches!(
                recon,
                KeyedStepOutcome::ReconciliationRequired { .. }
            ));
            assert!(shell3.pending_step_reconciliation_hold.is_some());
            shell3.pending_step_request_id.clone().expect("held key")
        };

        {
            let mut app = MaelstromIdeApp::with_data_root(&tmp);
            assert_eq!(
                app.state.studio_shell.pending_step_request_id.as_deref(),
                Some(held_key.as_str())
            );
            assert!(app
                .state
                .studio_shell
                .pending_step_reconciliation_hold
                .is_some());

            // Explicit operator acknowledgement clears hold and removes durable journal.
            let cleared = app
                .state
                .acknowledge_step_reconciliation_hold()
                .expect("acknowledge ok");
            assert_eq!(cleared.as_deref(), Some(held_key.as_str()));
            assert!(app.state.studio_shell.pending_step_request_id.is_none());
            assert!(app
                .state
                .studio_shell
                .pending_step_reconciliation_hold
                .is_none());
            assert!(!journal.exists());

            // After acknowledgement, next step mints a fresh key (`step-2`, `replayed: false`).
            let fresh = app
                .state
                .studio_shell
                .step_with_stable_key(1, |payload| Ok(host.handle_command(payload, 103)))
                .expect("fresh step after ack");
            assert!(
                matches!(
                    fresh,
                    KeyedStepOutcome::Completed {
                        ref operation_id,
                        replayed: false,
                        ..
                    } if operation_id == "step-2"
                ),
                "{fresh:?}"
            );
        }

        // 4. Corrupt durable journal fails closed into reconciliation hold and blocks new steps
        //    until acknowledged.
        std::fs::write(&journal, "{corrupt-json").expect("write corrupt");
        {
            let mut shell4 = studio_shell::StudioShellState::default();
            shell4.pipe_name = maelstrom_platform::deck_pipe_server::pipe_name_for_root(&tmp);
            assert!(shell4.bind_pending_step_journal(&journal).is_err());
            assert!(shell4.pending_step_reconciliation_hold.is_some());
            let blocked = shell4.step_with_stable_key(1, |_| {
                panic!("must not send step while corrupt-journal hold is active")
            });
            assert!(blocked.is_err());
            assert_eq!(shell4.acknowledge_step_reconciliation().unwrap(), None);
            assert!(!journal.exists());
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn shell_pane_step_button_binds_pending_step_journal_and_blocks_root_switch_on_hold() {
        let tmp_a =
            std::env::temp_dir().join(format!("maelstrom_ide_shell_bind_a_{}", std::process::id()));
        let tmp_b =
            std::env::temp_dir().join(format!("maelstrom_ide_shell_bind_b_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_a);
        let _ = std::fs::remove_dir_all(&tmp_b);
        std::fs::create_dir_all(&tmp_a).expect("mkdir a");
        std::fs::create_dir_all(&tmp_b).expect("mkdir b");
        let journal_a = tmp_a.join("studio-pending-step.toml");

        // 1. Clicking the shell pane step button (`step_host_pipe_for_ui`) with `host_data_root_input`
        //    set (and no prior manual bind call) must bind `<root>/studio-pending-step.toml` and
        //    persist the allocated key even when the pipe is unavailable (`TransportUnconfirmed`).
        let persisted_key = {
            let mut shell = studio_shell::StudioShellState::default();
            shell.host_data_root_input = tmp_a.display().to_string();
            let outcome = shell.step_host_pipe_for_ui().expect("unconfirmed outcome");
            assert!(
                matches!(
                    outcome,
                    maelstrom_platform::deck_pipe_server::KeyedStepOutcome::TransportUnconfirmed { .. }
                ),
                "{outcome:?}"
            );
            assert_eq!(
                shell.pending_step_journal_path.as_deref(),
                Some(journal_a.as_path())
            );
            assert!(
                journal_a.is_file(),
                "shell pane step button must persist pending key before send"
            );

            // Attempting to switch host data root while a pending step is unresolved fails closed.
            assert!(shell.bind_host_data_root(&tmp_b).is_err());
            assert_eq!(
                shell.pending_step_journal_path.as_deref(),
                Some(journal_a.as_path())
            );
            shell.pending_step_request_id.clone().expect("pending key")
        };

        // 2. A fresh preview app launched with `with_data_root(&tmp_a)` reloads that exact key.
        let app = MaelstromIdeApp::with_data_root(&tmp_a);
        assert_eq!(
            app.state.studio_shell.pending_step_request_id.as_deref(),
            Some(persisted_key.as_str())
        );
        assert_eq!(
            app.state.studio_shell.host_data_root_input,
            tmp_a.display().to_string()
        );

        let _ = std::fs::remove_dir_all(&tmp_a);
        let _ = std::fs::remove_dir_all(&tmp_b);
    }

    #[test]
    fn attach_probed_window_observe_rejects_zero_propagates_hwnd_to_packet_and_connects_pipe() {
        let mut state = IdeState::default();
        assert!(state.attach_probed_window_observe(0, 1234).is_err());

        // Offline local selection carries hwnd into AttachPacket.
        let offline = state
            .attach_probed_window_observe(0xBEEF, 4321)
            .expect("offline attach");
        assert!(offline.contains("0xBEEF"), "{offline}");
        let pkt = state.studio_shell.onboarding.build_attach_packet("w101");
        assert_eq!(pkt.hwnd, Some(0xBEEF));

        #[cfg(windows)]
        {
            let tmp = std::env::temp_dir()
                .join(format!("maelstrom_ide_attach_pipe_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).expect("mkdir");
            let pipe = maelstrom_platform::deck_pipe_server::pipe_name_for_root(&tmp);
            let pipe_srv = pipe.clone();
            let tmp_srv = tmp.clone();
            let handle = std::thread::spawn(move || {
                let mut host = maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(
                    &tmp_srv, None, None, 1,
                )
                .expect("open host");
                let _ = maelstrom_platform::deck_pipe_server::serve_named_pipe_loop(
                    &pipe_srv, None, &mut host,
                );
            });
            std::thread::sleep(std::time::Duration::from_millis(80));

            state.studio_shell.pipe_name = pipe.clone();
            let live_msg = state
                .attach_probed_window_observe(0xCAFE, 7777)
                .expect("pipe connect");
            assert!(live_msg.contains("0xCAFE"), "{live_msg}");
            assert_eq!(state.studio_shell.onboarding.attached_hwnd, Some(0xCAFE));
            assert_eq!(
                state
                    .host_live_status
                    .as_ref()
                    .and_then(|s| s.connected_hwnd),
                Some(0xCAFE)
            );

            state.disconnect_window_observe();
            assert_eq!(state.studio_shell.onboarding.attached_hwnd, None);
            assert_eq!(
                state
                    .host_live_status
                    .as_ref()
                    .and_then(|s| s.connected_hwnd),
                None
            );

            let _ =
                studio_shell::StudioShellState::send_pipe_command(&pipe, r#"{"command":"stop"}"#);
            let _ = handle.join();
            let _ = std::fs::remove_dir_all(&tmp);
        }
    }
}
