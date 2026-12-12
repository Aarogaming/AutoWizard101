//! Offline contracts for the tray supervisor state machine.
//!
//! No Win32 window is created, no host process is spawned, and no input is dispatched.

#[path = "support/tray_supervisor.rs"]
mod tray_supervisor;

use std::path::Path;
use tray_supervisor::{
    resolve_under, tray_supervisor_step, TrayHostSpec, TrayHostStatus, TraySupervisorAction,
};

fn spec() -> TrayHostSpec {
    TrayHostSpec {
        host_exe: Path::new("C:\\maelstrom\\maelstrom-runner.exe").to_path_buf(),
        data_root: Path::new("C:\\maelstrom\\data").to_path_buf(),
        games_dir: Path::new("C:\\maelstrom\\games").to_path_buf(),
        stop_file: Path::new("C:\\maelstrom\\data\\stop").to_path_buf(),
        max_restarts: 2,
        poll_ms: 250,
    }
}

#[test]
fn host_args_are_observe_only_and_bounded() {
    let s = spec();
    assert!(s.validate().is_ok());
    let args = s.host_args();
    assert_eq!(args[0], "--serve-pipe");
    assert!(args.contains(&String::from("--games-dir")));
    assert!(args.contains(&String::from("--stop-file")));
    assert!(!args.iter().any(|a| a == "--with-ll-hooks"));
    assert!(!args.iter().any(|a| a == "--live-input"));
}

#[test]
fn invalid_specs_are_refused() {
    let mut s = spec();
    s.poll_ms = 0;
    assert!(s.validate().is_err());
    s.poll_ms = 5_001;
    assert!(s.validate().is_err());
    s.poll_ms = 250;
    s.stop_file = Path::new("").to_path_buf();
    assert!(s.validate().is_err());
}

#[test]
fn stop_file_wins_over_every_other_state() {
    for status in [
        TrayHostStatus::Starting,
        TrayHostStatus::Running,
        TrayHostStatus::Restarting(1),
        TrayHostStatus::Exhausted,
    ] {
        let (next, action) = tray_supervisor_step(status, true, true, 2);
        assert_eq!(next, TrayHostStatus::StopRequested);
        assert_eq!(action, TraySupervisorAction::TerminateHost);
    }
}

#[test]
fn host_exits_are_restarted_within_the_bound() {
    let (next, action) = tray_supervisor_step(TrayHostStatus::Running, false, false, 2);
    assert_eq!(next, TrayHostStatus::Restarting(1));
    assert_eq!(action, TraySupervisorAction::SpawnHost);

    let (next, action) = tray_supervisor_step(next, false, false, 2);
    assert_eq!(next, TrayHostStatus::Restarting(2));
    assert_eq!(action, TraySupervisorAction::SpawnHost);

    let (next, action) = tray_supervisor_step(next, false, false, 2);
    assert_eq!(next, TrayHostStatus::Exhausted);
    assert_eq!(action, TraySupervisorAction::Quit);
}

#[test]
fn running_host_continues_and_restart_recovers_to_running() {
    let (next, action) = tray_supervisor_step(TrayHostStatus::Running, false, true, 2);
    assert_eq!(next, TrayHostStatus::Running);
    assert_eq!(action, TraySupervisorAction::Continue);

    let (next, action) = tray_supervisor_step(TrayHostStatus::Restarting(1), false, true, 2);
    assert_eq!(next, TrayHostStatus::Running);
    assert_eq!(action, TraySupervisorAction::Continue);
}

#[test]
fn path_resolution_rejects_absolute_escapes() {
    let base = Path::new("C:\\maelstrom");
    assert!(resolve_under(base, "data").is_ok());
    assert!(resolve_under(base, "C:\\other").is_err());
    assert!(resolve_under(base, "").is_err());
}
