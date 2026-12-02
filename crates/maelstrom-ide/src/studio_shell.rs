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

/// Side-by-side frame diff for Differential "Ghost Racing" A/B replay (`PROP-SCORE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostAbFrameDiff {
    pub frame_index: u64,
    pub baseline_input: String,
    pub candidate_input: String,
    pub baseline_card_id: String,
    pub candidate_card_id: String,
    pub diverged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioCommand {
    pub id: String,
    pub label: String,
    pub shortcut: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnboardingStage {
    AttachWindow,
    PickArchetypePreset,
    ShadowModeGrounding,
    DryRunVerify,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardingWizardState {
    pub stage: OnboardingStage,
    pub attached_exe: Option<String>,
    pub archetype: String,
    pub shadow_samples_collected: u32,
    pub dry_run_passed: bool,
}

impl Default for OnboardingWizardState {
    fn default() -> Self {
        Self {
            stage: OnboardingStage::AttachWindow,
            attached_exe: None,
            archetype: "3d-action".into(),
            shadow_samples_collected: 0,
            dry_run_passed: false,
        }
    }
}

impl OnboardingWizardState {
    pub fn advance(&mut self) {
        self.stage = match self.stage {
            OnboardingStage::AttachWindow if self.attached_exe.is_some() => {
                OnboardingStage::PickArchetypePreset
            }
            OnboardingStage::PickArchetypePreset => OnboardingStage::ShadowModeGrounding,
            OnboardingStage::ShadowModeGrounding if self.shadow_samples_collected >= 10 => {
                OnboardingStage::DryRunVerify
            }
            OnboardingStage::DryRunVerify if self.dry_run_passed => OnboardingStage::Completed,
            other => other,
        };
    }

    /// Builds a safe `Observe`-by-default [`maelstrom_core::onboard_packet::AttachPacket`]
    /// from the current Studio wizard state (`PROP-ONBOARD-ATTACH-01`).
    pub fn build_attach_packet(&self, slug: &str) -> maelstrom_core::onboard_packet::AttachPacket {
        maelstrom_core::onboard_packet::AttachPacket {
            slug: slug.to_string(),
            hwnd: None,
            process_name: self.attached_exe.clone(),
            mode: maelstrom_core::onboard_packet::OnboardPermissionMode::Observe,
            profile: maelstrom_core::onboard_packet::OnboardRunProfile::DryRun,
            record_path: None,
            expected_build_fingerprint: None,
            expected_image_sha256: None,
        }
    }

    /// Synchronizes wizard state directly from a host [`maelstrom_core::onboard_packet::OnboardSessionReport`].
    pub fn sync_from_report(
        &mut self,
        report: &maelstrom_core::onboard_packet::OnboardSessionReport,
    ) {
        use maelstrom_core::onboard_packet::OnboardTerminalDisposition;
        match report.disposition {
            OnboardTerminalDisposition::HardBlock | OnboardTerminalDisposition::Cancelled => {
                self.dry_run_passed = false;
            }
            OnboardTerminalDisposition::InProgress => {
                if self.attached_exe.is_none() && report.resolved_hwnd.is_some() {
                    self.attached_exe =
                        Some(format!("hwnd:0x{:X}", report.resolved_hwnd.unwrap_or(0)));
                }
                if report.candidate_bindings > 0 {
                    self.shadow_samples_collected = self
                        .shadow_samples_collected
                        .max((report.candidate_bindings as u32).saturating_mul(10));
                }
                self.stage = OnboardingStage::ShadowModeGrounding;
            }
            OnboardTerminalDisposition::Complete => {
                if report.cleanup_verified {
                    self.dry_run_passed = true;
                    self.stage = OnboardingStage::Completed;
                }
            }
        }
    }
}

/// Pure-state model for the 4-zone Maelstrom Studio shell.
/// Live back-end health & self-scaling telemetry surfaced in Studio `ArbiterTelemetry`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHealthTelemetry {
    pub resource_tier: String,
    pub gpu_name: String,
    pub target_capture_hz: u32,
    pub vram_budget_mib: u64,
    pub tick_slack_us: u32,
    pub late_discards: usize,
    pub multiview_status: String,
    pub drift_verdict: String,
    pub pool_reuses: u64,
    pub pool_dropped_frames: u64,
    pub pool_high_water_bytes: usize,
}

impl Default for RuntimeHealthTelemetry {
    fn default() -> Self {
        Self {
            resource_tier: "Unprobed".into(),
            gpu_name: "Unknown".into(),
            target_capture_hz: 0,
            vram_budget_mib: 0,
            tick_slack_us: 0,
            late_discards: 0,
            multiview_status: "Unknown".into(),
            drift_verdict: "Stable".into(),
            pool_reuses: 0,
            pool_dropped_frames: 0,
            pool_high_water_bytes: 0,
        }
    }
}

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
    pub onboarding: OnboardingWizardState,
    pub draft_manifest_json: String,
    pub draft_manifest_status: Option<String>,
    pub os_capabilities_line: String,
    pub pipe_name: String,
    pub last_pipe_response: Option<String>,
    pub install_dir_input: String,
    pub mpck_path_input: String,
    pub mpck_status_line: Option<String>,
    pub health_telemetry: RuntimeHealthTelemetry,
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
                StudioCommand {
                    id: "mpck.verify".into(),
                    label: "Verify & Inspect MPCK Cartridge (.mpck)".into(),
                    shortcut: Some("Ctrl+Shift+M".into()),
                },
                StudioCommand {
                    id: "mpck.inspect_routines".into(),
                    label: "Inspect Cartridge BuildSpecs & Tables (.mpck)".into(),
                    shortcut: None,
                },
                StudioCommand {
                    id: "mpck.invoke_wasm".into(),
                    label: "Invoke Sandboxed Game WASM Sidecar (.mpck)".into(),
                    shortcut: None,
                },
            ],
            input_roll: Vec::new(),
            selected_frame: 0,
            onboarding: OnboardingWizardState::default(),
            draft_manifest_json: r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","archetype":"3d-action"}"#.to_string(),
            draft_manifest_status: None,
            os_capabilities_line: "Native Capabilities: unprobed".to_string(),
            pipe_name: String::new(),
            last_pipe_response: None,
            install_dir_input: "dist/maelstrom-user".to_string(),
            mpck_path_input: "dist/minecraft.mpck".to_string(),
            mpck_status_line: None,
            health_telemetry: RuntimeHealthTelemetry::default(),
        }
    }
}

impl StudioShellState {
    /// Parses a `RustJobDeckHost` `"hardware-profile"` JSON response into `health_telemetry`.
    pub fn ingest_hardware_profile_json(&mut self, raw_json: &str) -> bool {
        let Some(parsed) =
            maelstrom_platform::deck_pipe_server::parse_hardware_profile_response(raw_json)
        else {
            return false;
        };
        if !parsed.gpu_name.is_empty() {
            self.health_telemetry.gpu_name = parsed.gpu_name;
        }
        if !parsed.resource_tier.is_empty() {
            self.health_telemetry.resource_tier = parsed.resource_tier;
        }
        self.health_telemetry.target_capture_hz = parsed.target_capture_hz;
        self.health_telemetry.vram_budget_mib = parsed.vram_budget_mib;
        true
    }

    /// Parses a `RustJobDeckHost` `"host-tick"` JSON response into `health_telemetry`.
    pub fn ingest_host_tick_json(&mut self, raw_json: &str) -> bool {
        let Some(parsed) =
            maelstrom_platform::deck_pipe_server::parse_host_tick_health_response(raw_json)
        else {
            return false;
        };
        self.health_telemetry.tick_slack_us = parsed.tick_slack_us;
        self.health_telemetry.late_discards = parsed.late_discards;
        if !parsed.multiview_status.is_empty() {
            self.health_telemetry.multiview_status = parsed.multiview_status;
        }
        self.health_telemetry.pool_reuses = parsed.pool_reuses;
        self.health_telemetry.pool_dropped_frames = parsed.pool_dropped_frames;
        self.health_telemetry.pool_high_water_bytes = parsed.pool_high_water_bytes;
        true
    }

    /// Inspects embedded `BuildSpec`s and SHA-256-pinned domain tables inside `mpck_path` offline.
    pub fn inspect_mpck_routines_offline(&mut self, mpck_path: &str) -> Result<String, String> {
        let routines = maelstrom_platform::mpck_tools::mpck_inspect_routines_file(
            std::path::Path::new(mpck_path),
        )?;
        let line = format!(
            "MPCK Routines OK: build_specs={}, data_tables={}, affordances={}",
            routines.build_specs.len(),
            routines.data_table_digests.len(),
            routines.affordance_rules.len(),
        );
        self.mpck_status_line = Some(line.clone());
        Ok(line)
    }

    /// Executes a SHA-256-verified `.mpck` external WASM sidecar strictly offline via `WasmAdapterHost`.
    pub fn invoke_mpck_wasm_offline(
        &mut self,
        mpck_path: &str,
        workspace_dir: &str,
        blob_id: &str,
        payload: &str,
    ) -> Result<String, String> {
        let out = maelstrom_platform::mpck_tools::mpck_invoke_wasm_sidecar(
            std::path::Path::new(mpck_path),
            std::path::Path::new(workspace_dir),
            blob_id,
            payload.as_bytes(),
            50_000,
        )?;
        let text = String::from_utf8_lossy(&out).into_owned();
        self.mpck_status_line = Some(format!("WASM {blob_id}: {text}"));
        Ok(text)
    }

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

    /// Returns all `frame_index` values flagged with a Shadow Mode disagreement bookmark (`PROP-SHADOW-01`).
    pub fn shadow_disagreement_frames(&self) -> Vec<u64> {
        self.input_roll
            .iter()
            .filter(|e| e.shadow_disagreement)
            .map(|e| e.frame_index)
            .collect()
    }

    /// Projects [`maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark`] entries into `input_roll`
    /// and advances `onboarding.shadow_samples_collected`.
    pub fn ingest_shadow_bookmarks(
        &mut self,
        active_card_id: &str,
        bookmarks: &[maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark],
    ) {
        for bm in bookmarks {
            let ts_ms = bm.timestamp_ms.max(0.0) as u64;
            let frame_idx = (ts_ms / 16).max(self.input_roll.len() as u64);
            self.push_input_roll(InputRollEntry {
                frame_index: frame_idx,
                timestamp_ms: ts_ms,
                input_summary: format!("ShadowDelta({:.1}deg)", bm.angular_error_deg),
                drive_mode: "ShadowObserve".to_string(),
                active_card_id: active_card_id.to_string(),
                shadow_disagreement: true,
            });
        }
        self.onboarding.shadow_samples_collected = self
            .onboarding
            .shadow_samples_collected
            .saturating_add(bookmarks.len() as u32);
    }

    /// Computes frame-aligned Differential "Ghost Racing" A/B diffs between a `baseline` and
    /// `candidate` [`InputRollEntry`] trace (`PROP-SCORE-01`).
    pub fn diff_input_rolls(
        baseline: &[InputRollEntry],
        candidate: &[InputRollEntry],
    ) -> Vec<GhostAbFrameDiff> {
        let mut cand_by_frame = std::collections::BTreeMap::new();
        for c in candidate {
            cand_by_frame.insert(c.frame_index, c);
        }
        let mut out = Vec::with_capacity(baseline.len());
        for b in baseline {
            if let Some(c) = cand_by_frame.get(&b.frame_index) {
                let diverged =
                    b.input_summary != c.input_summary || b.active_card_id != c.active_card_id;
                out.push(GhostAbFrameDiff {
                    frame_index: b.frame_index,
                    baseline_input: b.input_summary.clone(),
                    candidate_input: c.input_summary.clone(),
                    baseline_card_id: b.active_card_id.clone(),
                    candidate_card_id: c.active_card_id.clone(),
                    diverged,
                });
            }
        }
        out
    }

    /// Validates an adapter/game-pack `manifest.json` natively in Rust without Python.
    pub fn validate_pack_manifest_json(json: &str) -> Result<String, String> {
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(json)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        let warns = manifest.detect_3d_action_keymap_anomalies();
        Ok(format!(
            "valid: {} (pack={}, archetype={:?}, warnings={})",
            manifest.game_id,
            manifest.pack_revision,
            manifest.archetype,
            warns.len()
        ))
    }

    /// Validates and persists a workspace `manifest.json` natively in Rust (replacing Tk Workshop save).
    pub fn save_draft_manifest_to_workspace(
        games_dir: &std::path::Path,
        slug: &str,
        json: &str,
    ) -> Result<std::path::PathBuf, String> {
        if slug.trim().is_empty()
            || slug.contains("..")
            || slug.contains('/')
            || slug.contains('\\')
        {
            return Err("invalid workspace slug".into());
        }
        let _manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(json)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        let ws_dir = games_dir.join(slug);
        std::fs::create_dir_all(&ws_dir)
            .map_err(|e| format!("create workspace dir {}: {e}", ws_dir.display()))?;
        let out_path = ws_dir.join("manifest.json");
        std::fs::write(&out_path, json)
            .map_err(|e| format!("write {}: {e}", out_path.display()))?;
        Ok(out_path)
    }

    /// Loads a workspace `manifest.json` natively in Rust (replacing Tk Workshop load).
    pub fn load_draft_manifest_from_workspace(
        games_dir: &std::path::Path,
        slug: &str,
    ) -> Result<String, String> {
        if slug.trim().is_empty()
            || slug.contains("..")
            || slug.contains('/')
            || slug.contains('\\')
        {
            return Err("invalid workspace slug".into());
        }
        let path = games_dir.join(slug).join("manifest.json");
        let raw =
            std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let _ = maelstrom_core::adapter_manifest::AdapterManifest::from_json(&raw)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        Ok(raw)
    }

    /// Checks whether a pack manifest is ready for live qualification (`PROP-ATTACH-01`).
    pub fn validate_pack_live_ready(json: &str) -> Result<String, String> {
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(json)
            .map_err(|e| format!("invalid manifest: {e:?}"))?;
        manifest.validate_live_qualification_ready()?;
        Ok(format!(
            "live-ready: {} (fingerprint={:?})",
            manifest.game_id, manifest.game_build_fingerprint
        ))
    }

    /// Verifies a Pure-Rust per-user installation directory (`maelstrom-install.json`).
    pub fn verify_user_install_dir(dir: &std::path::Path) -> Result<String, String> {
        let m = maelstrom_platform::rust_installer::verify_per_user_install(dir)?;
        Ok(format!(
            "verified {} v{} ({} files)",
            m.app_name,
            m.version,
            m.files.len()
        ))
    }

    /// Stages a Pure-Rust per-user installation of the current executable into `dir`.
    pub fn stage_user_install_dir(dir: &std::path::Path) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("resolve current_exe: {e}"))?;
        let name = exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("maelstrom-rust-preview.exe");
        let rel = format!("bin/{name}");
        let m = maelstrom_platform::rust_installer::stage_per_user_install(
            &[(exe.as_path(), rel.as_str())],
            dir,
            env!("CARGO_PKG_VERSION"),
        )?;
        Ok(format!(
            "staged {} v{} ({} files)",
            m.app_name,
            m.version,
            m.files.len()
        ))
    }

    /// Uninstalls a Pure-Rust per-user installation from `dir` (preserving `data/`).
    pub fn uninstall_user_install_dir(dir: &std::path::Path) -> Result<String, String> {
        let removed = maelstrom_platform::rust_installer::uninstall_per_user_install(dir)?;
        Ok(format!("uninstalled {} file(s)", removed.len()))
    }

    /// Probes native OS perception/input capabilities and updates `os_capabilities_line`.
    pub fn probe_os_capabilities(&mut self) {
        let caps = maelstrom_platform::client_memory::OsPerceptionCapabilities::current();
        self.os_capabilities_line = format!(
            "Native Capabilities: gdi={}, send_input={}, lease={}, wgc={}, ocr={}, wasapi_pid={}",
            caps.gdi_capture,
            caps.send_input_scancode,
            caps.os_input_lease,
            caps.winrt_wgc_wired,
            caps.winrt_ocr_wired,
            caps.wasapi_process_loopback_wired,
        );
    }

    /// Sends one 4-byte LE framed JSON command to a `RustJobDeckHost` named pipe.
    ///
    /// Retries briefly across transient single-instance `CreateNamedPipeW` reopen gaps
    /// (`NotFound` / Win32 `ERROR_PIPE_BUSY` = `231`) so back-to-back UI commands succeed reliably.
    pub fn send_pipe_command(pipe_name: &str, command_json: &str) -> Result<String, String> {
        if pipe_name.trim().is_empty() {
            return Err("pipe_name is empty".into());
        }
        #[cfg(windows)]
        {
            let mut last_err = String::new();
            let mut pipe_opt = None;
            for attempt in 0..20 {
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(pipe_name)
                {
                    Ok(p) => {
                        pipe_opt = Some(p);
                        break;
                    }
                    Err(e) => {
                        last_err = format!("open pipe {pipe_name}: {e}");
                        let transient = e.kind() == std::io::ErrorKind::NotFound
                            || e.raw_os_error() == Some(231);
                        if !transient {
                            break;
                        }
                        if attempt < 19 {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    }
                }
            }
            let mut pipe = pipe_opt.ok_or(last_err)?;
            maelstrom_platform::deck_pipe_server::write_frame(&mut pipe, command_json.as_bytes())?;
            let resp = maelstrom_platform::deck_pipe_server::read_frame(&mut pipe)?;
            String::from_utf8(resp).map_err(|e| format!("utf8 pipe response: {e}"))
        }
        #[cfg(not(windows))]
        {
            let _ = command_json;
            Err("named-pipe client requires Windows".into())
        }
    }

    /// Maps host runtime state to the native Win32 `TrayStatus`.
    pub fn derive_tray_status(
        paused: bool,
        stopped: bool,
        recovery_required: bool,
        observing: bool,
    ) -> maelstrom_platform::tray_host::TrayStatus {
        use maelstrom_platform::tray_host::TrayStatus;
        if recovery_required {
            TrayStatus::RecoveryHold
        } else if stopped {
            TrayStatus::Stopped
        } else if paused {
            TrayStatus::Paused
        } else if observing {
            TrayStatus::Observing
        } else {
            TrayStatus::Idle
        }
    }

    /// Dispatches a JSON command to `self.pipe_name` and records the result in `last_pipe_response`.
    pub fn dispatch_pipe_action(&mut self, command_json: &str) {
        self.last_pipe_response = Some(
            match Self::send_pipe_command(&self.pipe_name, command_json) {
                Ok(r) => r,
                Err(e) => format!("error: {e}"),
            },
        );
    }

    /// Renders the 4-zone Obsidian/Cyan Maelstrom Studio dashboard inside an `egui::Ui`.
    pub fn render_studio_shell(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.colored_label(StudioTheme::ACCENT_CYAN, "MAELSTROM STUDIO");
            let tray = Self::derive_tray_status(false, false, false, !self.pipe_name.is_empty());
            ui.label(tray.tooltip());
            if ui.button("60 Hz Kinetic").clicked() {
                self.apply_preset(WorkloadPreset::KineticLoop60Hz);
            }
            if ui.button("W101 Combat").clicked() {
                self.apply_preset(WorkloadPreset::Wizard101Combat);
            }
            if ui.button("Unseen Onboarding").clicked() {
                self.apply_preset(WorkloadPreset::UnseenGameOnboarding);
            }
            if ui.button("Cmd Palette (Ctrl+Shift+P)").clicked() {
                self.command_palette_open = !self.command_palette_open;
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!(
                "Workspace: {} | Onboarding: {:?} | Latency: {} | Determinism: {} | Novelty: {}",
                self.active_workspace.as_deref().unwrap_or("none"),
                self.onboarding.stage,
                self.latency_strictness,
                self.determinism_priority,
                self.environment_novelty
            ));
        });
        if self.command_palette_open {
            ui.group(|ui| {
                ui.text_edit_singleline(&mut self.command_query);
                let labels: Vec<String> = self
                    .filtered_commands()
                    .into_iter()
                    .map(|c| c.label.clone())
                    .collect();
                for lbl in labels {
                    ui.label(lbl);
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(&self.os_capabilities_line);
            if ui.button("Probe OS").clicked() {
                self.probe_os_capabilities();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Host Pipe:");
            ui.text_edit_singleline(&mut self.pipe_name);
            if ui.button("Ping Host").clicked() {
                self.dispatch_pipe_action(r#"{"command":"ping"}"#);
            }
            if ui.button("Select Adapter").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"adapter-select","slug":"{slug}"}}"#
                ));
            }
            if ui.button("Onboard Start (Observe)").clicked() {
                let slug = self
                    .active_workspace
                    .clone()
                    .unwrap_or_else(|| "minecraft".to_string());
                let pkt = self.onboarding.build_attach_packet(&slug);
                let cmd = maelstrom_platform::onboard_attach::format_onboard_start_request(&pkt);
                self.dispatch_pipe_action(&cmd);
                if let Some(ref raw) = self.last_pipe_response {
                    if let Some(rep) =
                        maelstrom_platform::onboard_attach::parse_onboard_response_report(raw)
                    {
                        self.onboarding.sync_from_report(&rep);
                    }
                }
            }
            if ui.button("Onboard Stop & Verify").clicked() {
                self.dispatch_pipe_action(r#"{"command":"onboard-stop"}"#);
                if let Some(ref raw) = self.last_pipe_response {
                    if let Some(rep) =
                        maelstrom_platform::onboard_attach::parse_onboard_response_report(raw)
                    {
                        self.onboarding.sync_from_report(&rep);
                    }
                }
            }
            if ui.button("Acquire Lease").clicked() {
                self.dispatch_pipe_action(
                    r#"{"command":"lease-acquire","owner":"maelstrom-studio"}"#,
                );
            }
            if ui.button("Release Lease").clicked() {
                self.dispatch_pipe_action(r#"{"command":"lease-release"}"#);
            }
            if ui.button("Verify Cleanup").clicked() {
                self.dispatch_pipe_action(r#"{"command":"cleanup-verify"}"#);
            }
            if ui.button("Stop Host").clicked() {
                self.dispatch_pipe_action(r#"{"command":"stop"}"#);
            }
            if ui.button("Preflight Window").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"preflight-window","slug":"{slug}"}}"#
                ));
            }
            if ui.button("Test Sensor (Pipe)").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"evaluate-sensors","slug":"{slug}"}}"#
                ));
            }
            if ui.button("Host Tick").clicked() {
                self.dispatch_pipe_action(r#"{"command":"host-tick"}"#);
            }
            if ui.button("Leaf Dry-Run").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.dispatch_pipe_action(&format!(
                    r#"{{"command":"leaf-execute-sequence","slug":"{slug}","actions":["MoveForward"],"dry_run":true}}"#
                ));
            }
            if ui.button("W101 Garden Status").clicked() {
                self.dispatch_pipe_action(r#"{"command":"w101-gardening-status"}"#);
            }
            if ui.button("W101 Fishing Step").clicked() {
                self.dispatch_pipe_action(
                    r#"{"command":"w101-fishing-step","current_energy":50,"max_energy":100,"verified":true}"#,
                );
            }
            if let Some(ref resp) = self.last_pipe_response {
                ui.label(resp);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Manifest JSON:");
            ui.text_edit_singleline(&mut self.draft_manifest_json);
            if ui.button("Validate Pack").clicked() {
                self.draft_manifest_status = Some(
                    match Self::validate_pack_manifest_json(&self.draft_manifest_json) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Check Live-Ready").clicked() {
                self.draft_manifest_status = Some(
                    match Self::validate_pack_live_ready(&self.draft_manifest_json) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Load Manifest").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                match Self::load_draft_manifest_from_workspace(std::path::Path::new("games"), slug)
                {
                    Ok(raw) => {
                        self.draft_manifest_json = raw;
                        self.draft_manifest_status =
                            Some(format!("loaded: games/{slug}/manifest.json"));
                    }
                    Err(err) => self.draft_manifest_status = Some(err),
                }
            }
            if ui.button("Save Manifest").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                self.draft_manifest_status = Some(
                    match Self::save_draft_manifest_to_workspace(
                        std::path::Path::new("games"),
                        slug,
                        &self.draft_manifest_json,
                    ) {
                        Ok(p) => format!("saved: {}", p.display()),
                        Err(err) => err,
                    },
                );
            }
            if let Some(ref status) = self.draft_manifest_status {
                ui.label(status);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Install Dir:");
            ui.text_edit_singleline(&mut self.install_dir_input);
            if ui.button("Stage Install").clicked() {
                self.last_pipe_response = Some(
                    match Self::stage_user_install_dir(std::path::Path::new(
                        &self.install_dir_input,
                    )) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Verify Install").clicked() {
                self.last_pipe_response = Some(
                    match Self::verify_user_install_dir(std::path::Path::new(
                        &self.install_dir_input,
                    )) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
            if ui.button("Uninstall").clicked() {
                self.last_pipe_response = Some(
                    match Self::uninstall_user_install_dir(std::path::Path::new(
                        &self.install_dir_input,
                    )) {
                        Ok(msg) => msg,
                        Err(err) => err,
                    },
                );
            }
        });
        if !self.input_roll.is_empty() {
            ui.separator();
            let disagreements = self.shadow_disagreement_frames();
            ui.label(format!(
                "InputRoll Frames: {} | Shadow Disagreement Bookmarks: {}",
                self.input_roll.len(),
                disagreements.len()
            ));
            for entry in self.input_roll.iter().rev().take(4) {
                let color = if entry.shadow_disagreement {
                    StudioTheme::STATUS_WARN
                } else {
                    StudioTheme::STATUS_OK
                };
                ui.colored_label(
                    color,
                    format!(
                        "#{} ({}ms) [{}] {} -> {}",
                        entry.frame_index,
                        entry.timestamp_ms,
                        entry.drive_mode,
                        entry.active_card_id,
                        entry.input_summary
                    ),
                );
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!(
                "Multi-Radix 64x64 Canvas: {}px ViT-16 (4 zones: Lease | Nav/Ternary | Sensors/MCP | PLC/Proposals)",
                maelstrom_core::multi_radix_frame::GRID_SIDE
                    * maelstrom_core::multi_radix_frame::VIT_PATCH_16
            ));
            if ui.button("Sync Multi-Radix Canvas").clicked() {
                self.dispatch_pipe_action(r#"{"command":"multi-radix-canvas","patch_px":16}"#);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("MPCK Cartridge (.mpck):");
            ui.text_edit_singleline(&mut self.mpck_path_input);
            if ui.button("Verify .mpck").clicked() {
                let allowed = vec![
                    String::from("skeleton_read"),
                    String::from("fact_publish"),
                    String::from("propose_only"),
                ];
                self.mpck_status_line = Some(
                    match maelstrom_platform::mpck_tools::mpck_verify_file(
                        std::path::Path::new(&self.mpck_path_input),
                        &allowed,
                    ) {
                        Ok(rep) => format!(
                            "OK {}@{} stage={} blocks={}",
                            rep.inspection.pack_id,
                            rep.inspection.pack_revision,
                            rep.highest_stage_reached,
                            rep.inspection.blocks.len()
                        ),
                        Err(e) => format!("ERR: {e}"),
                    },
                );
            }
            if ui.button("Pack Workspace .mpck (Pipe)").clicked() {
                let slug = self.active_workspace.as_deref().unwrap_or("minecraft");
                let escaped_out = self
                    .mpck_path_input
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"");
                let cmd = format!(
                    r#"{{"command":"mpck-pack-workspace","slug":"{slug}","output_path":"{escaped_out}"}}"#
                );
                self.dispatch_pipe_action(&cmd);
            }
        });
        if let Some(ref st) = self.mpck_status_line {
            ui.label(st);
        }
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

        shell.command_query = "mpck".into();
        let mpck_hits = shell.filtered_commands();
        assert_eq!(mpck_hits.len(), 3);
        assert_eq!(mpck_hits[0].id, "mpck.verify");
        assert_eq!(mpck_hits[1].id, "mpck.inspect_routines");
        assert_eq!(mpck_hits[2].id, "mpck.invoke_wasm");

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
        assert_eq!(shell.shadow_disagreement_frames(), vec![42]);

        // Ghost Racing A/B diff & ShadowDisagreementBookmark ingestion
        let mut cand_entry = shell.input_roll[0].clone();
        cand_entry.input_summary = "W+MouseDx(0)".into();
        let ab = StudioShellState::diff_input_rolls(&shell.input_roll, &[cand_entry]);
        assert_eq!(ab.len(), 1);
        assert!(ab[0].diverged);

        shell.ingest_shadow_bookmarks(
            "mc.walk_tree",
            &[maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark {
                timestamp_ms: 960.0,
                predicted_heading_rad: 0.0,
                human_heading_rad: 0.8,
                angular_error_deg: 45.8,
            }],
        );
        assert_eq!(shell.shadow_disagreement_frames().len(), 2);

        // 5-Minute Onboarding wizard progression
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::AttachWindow); // gated on attached_exe
        shell.onboarding.attached_exe = Some("Minecraft.Windows.exe".into());
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::PickArchetypePreset);
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::ShadowModeGrounding);
        shell.onboarding.shadow_samples_collected = 12;
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::DryRunVerify);
        shell.onboarding.dry_run_passed = true;
        shell.onboarding.advance();
        assert_eq!(shell.onboarding.stage, OnboardingStage::Completed);

        // AttachPacket & host report synchronization
        let mut wiz = OnboardingWizardState::default();
        wiz.attached_exe = Some("WizardGraphicalClient.exe".into());
        let pkt = wiz.build_attach_packet("w101");
        assert!(pkt.validate().is_ok());
        assert_eq!(
            pkt.mode,
            maelstrom_core::onboard_packet::OnboardPermissionMode::Observe
        );
        let done_rep = maelstrom_core::onboard_packet::OnboardSessionReport {
            slug: "w101".into(),
            mode: maelstrom_core::onboard_packet::OnboardPermissionMode::Observe,
            profile: maelstrom_core::onboard_packet::OnboardRunProfile::DryRun,
            disposition: maelstrom_core::onboard_packet::OnboardTerminalDisposition::Complete,
            resolved_hwnd: Some(0x1234),
            resolved_pid: Some(777),
            build_fingerprint: Some("w101-r13".into()),
            live_ready: true,
            wgc_capture_opened: false,
            hud_roi_count: 2,
            sensor_health_count: 2,
            candidate_bindings: 1,
            unbound_entities: Vec::new(),
            autofill_patch_set_digest: Some("abcd".into()),
            cleanup_verified: true,
            audit_tip_hash: Some("tip".into()),
            block_reason: None,
        };
        wiz.sync_from_report(&done_rep);
        assert_eq!(wiz.stage, OnboardingStage::Completed);
        assert!(wiz.dry_run_passed);

        let ok = StudioShellState::validate_pack_manifest_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","archetype":"3d-action"}"#,
        )
        .expect("valid manifest");
        assert!(ok.contains("minecraft"));
        assert!(StudioShellState::validate_pack_manifest_json("{bad").is_err());

        // Live-ready check fails closed on missing/"auto" fingerprint and passes on pinned fingerprint.
        assert!(StudioShellState::validate_pack_live_ready(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"auto"}"#,
        )
        .is_err());
        let live_ok = StudioShellState::validate_pack_live_ready(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"mc-1.21.4-sha256:abc"}"#,
        )
        .expect("pinned fingerprint");
        assert!(live_ok.contains("live-ready"));

        shell.probe_os_capabilities();
        assert!(shell.os_capabilities_line.contains("send_input="));
        assert!(StudioShellState::send_pipe_command("", r#"{"command":"ping"}"#).is_err());

        use maelstrom_platform::tray_host::TrayStatus;
        assert_eq!(
            StudioShellState::derive_tray_status(false, false, true, true),
            TrayStatus::RecoveryHold
        );
        assert_eq!(
            StudioShellState::derive_tray_status(true, true, false, false),
            TrayStatus::Stopped
        );
        assert_eq!(
            StudioShellState::derive_tray_status(false, false, false, true),
            TrayStatus::Observing
        );

        // Studio inspects real games/w101 BuildSpecs and invokes sandboxed WASM sidecars offline.
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root");
        let games_dir = repo_root.join("games");
        let studio_tmp = std::env::temp_dir().join(format!("maelstrom-ide-mpck-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&studio_tmp);
        let w101_mpck = studio_tmp.join("studio_w101.mpck");
        maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
            &games_dir,
            "w101",
            &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
                pack_id: "studio-w101".into(),
                external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                    blob_id: "wasm.w101_minigame".into(),
                    relative_path: "sidecars/w101_minigame_adapter.wat".into(),
                    license_spdx: "MIT".into(),
                }],
                ..Default::default()
            },
            &w101_mpck,
        )
        .expect("compile studio w101 mpck");
        let routines_summary = shell
            .inspect_mpck_routines_offline(&w101_mpck.to_string_lossy())
            .expect("inspect routines");
        assert!(routines_summary.contains("build_specs=2"));
        let wasm_out = shell
            .invoke_mpck_wasm_offline(
                &w101_mpck.to_string_lossy(),
                &games_dir.join("w101").to_string_lossy(),
                "wasm.w101_minigame",
                "4",
            )
            .expect("invoke w101 wasm from Studio");
        assert!(wasm_out.contains("ExitAfterMaxXp"));
        let _ = std::fs::remove_dir_all(&studio_tmp);
    }

    #[cfg(windows)]
    #[test]
    fn studio_shell_talks_to_rust_job_deck_host_over_windows_named_pipe() {
        use maelstrom_platform::deck_pipe_server::{
            serve_single_named_pipe_request, RustJobDeckHost,
        };
        use std::thread;

        let tmp = std::env::temp_dir().join(format!("maelstrom-ide-pipe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let pipe = format!(r"\\.\pipe\maelstrom-ide-e2e-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server_dir = tmp.clone();

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut host =
                    RustJobDeckHost::open(&server_dir, None, None, 10).expect("open host");
                let _ = ready_tx.send(());
                serve_single_named_pipe_request(&server_pipe, |req| host.handle_command(req, 11))
            })
            .expect("spawn server");
        let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(5));

        let mut resp = Err("not connected".to_string());
        for _ in 0..25 {
            resp = StudioShellState::send_pipe_command(&pipe, r#"{"command":"capabilities"}"#);
            if resp.is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        if resp.is_err() {
            let srv = handle.join();
            panic!("studio pipe failed: client={resp:?}, server={srv:?}");
        }
        let body = resp.expect("studio pipe response");
        assert!(body.contains("rust-job-deck-host"));
        assert!(body.contains("leaf-execute-sequence"));
        assert!(body.contains("w101-fishing-step"));

        handle.join().unwrap().expect("server ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
