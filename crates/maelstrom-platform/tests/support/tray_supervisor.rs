//! Pure state machine for the Rust tray supervisor.
//!
//! Included by path from `maelstrom-tray-supervisor` because `lib.rs` is owned by another active
//! claim. This file owns no ambient process, clock, window or input authority: every observation is
//! injected and every transition is total.
// Some helpers are used only by the offline test crate, not by the supervisor binary.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Bootstrap inputs for the resident host. All paths are injected by the bin's argument parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayHostSpec {
    pub host_exe: PathBuf,
    pub data_root: PathBuf,
    pub games_dir: PathBuf,
    pub stop_file: PathBuf,
    pub max_restarts: u32,
    pub poll_ms: u64,
}

impl TrayHostSpec {
    /// Renders the host arguments. No hooks are enabled: the tray supervisor starts in Observe.
    #[must_use]
    pub fn host_args(&self) -> Vec<String> {
        vec![
            String::from("--serve-pipe"),
            self.data_root.to_string_lossy().into_owned(),
            String::from("--games-dir"),
            self.games_dir.to_string_lossy().into_owned(),
            String::from("--stop-file"),
            self.stop_file.to_string_lossy().into_owned(),
        ]
    }

    /// Refuses a spec that could not produce a bounded, single-owner host.
    pub fn validate(&self) -> Result<(), String> {
        if self.host_exe.as_os_str().is_empty() {
            return Err(String::from("host_exe must not be empty"));
        }
        if self.data_root.as_os_str().is_empty() || self.games_dir.as_os_str().is_empty() {
            return Err(String::from("data_root and games_dir must not be empty"));
        }
        if self.stop_file.as_os_str().is_empty() {
            return Err(String::from("stop_file must not be empty"));
        }
        if self.poll_ms == 0 || self.poll_ms > 5_000 {
            return Err(String::from("poll_ms must be in 1..=5000"));
        }
        Ok(())
    }
}

/// Observable state of the supervised host, used for the tray tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayHostStatus {
    Starting,
    Running,
    Restarting(u32),
    StopRequested,
    Exhausted,
}

impl TrayHostStatus {
    /// Short tooltip text; no secret, PID or unstable path is exposed in the tray.
    #[must_use]
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Starting => "Maelstrom (starting - Observe)",
            Self::Running => "Maelstrom (Observing - read only)",
            Self::Restarting(_) => "Maelstrom (restarting host - Observe)",
            Self::StopRequested => "Maelstrom (stopping)",
            Self::Exhausted => "Maelstrom (host stopped - restart limit)",
        }
    }
}

/// One supervisor decision. All outcomes are explicit; no branch blocks or panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraySupervisorAction {
    Continue,
    SpawnHost,
    TerminateHost,
    Quit,
}

/// Pure per-tick transition. `stop_file_present` and `child_running` are injected by the bin.
#[must_use]
pub fn tray_supervisor_step(
    status: TrayHostStatus,
    stop_file_present: bool,
    child_running: bool,
    max_restarts: u32,
) -> (TrayHostStatus, TraySupervisorAction) {
    if stop_file_present {
        return (
            TrayHostStatus::StopRequested,
            TraySupervisorAction::TerminateHost,
        );
    }
    match status {
        TrayHostStatus::Starting => (TrayHostStatus::Starting, TraySupervisorAction::SpawnHost),
        TrayHostStatus::Running => {
            if child_running {
                (TrayHostStatus::Running, TraySupervisorAction::Continue)
            } else {
                let restarts = 1;
                if restarts <= max_restarts {
                    (
                        TrayHostStatus::Restarting(restarts),
                        TraySupervisorAction::SpawnHost,
                    )
                } else {
                    (TrayHostStatus::Exhausted, TraySupervisorAction::Quit)
                }
            }
        }
        TrayHostStatus::Restarting(count) => {
            if child_running {
                (TrayHostStatus::Running, TraySupervisorAction::Continue)
            } else if count < max_restarts {
                (
                    TrayHostStatus::Restarting(count + 1),
                    TraySupervisorAction::SpawnHost,
                )
            } else {
                (TrayHostStatus::Exhausted, TraySupervisorAction::Quit)
            }
        }
        TrayHostStatus::StopRequested => (status, TraySupervisorAction::TerminateHost),
        TrayHostStatus::Exhausted => (status, TraySupervisorAction::Quit),
    }
}

/// Resolves a path from an injected base directory, rejecting absolute escapes.
pub fn resolve_under(base: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || Path::new(name).is_absolute() {
        return Err(String::from("name must be relative and non-empty"));
    }
    Ok(base.join(name))
}
