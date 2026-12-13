//! Offline contracts for the per-user Startup-folder launcher.
//!
//! No scheduled task is created, no process is launched, and no real user profile is touched.
//! Every path is injected into the pure helper in `tray_host`.

use maelstrom_platform::tray_host::{
    install_startup_script, render_startup_script, startup_script_matches, startup_script_path,
    StartupInstallOutcome, StartupLaunchSpec,
};
use std::path::{Path, PathBuf};

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "maelstrom-startup-tests-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

#[test]
fn rendered_script_uses_startup_folder_and_no_scheduler() {
    let dir = scratch();
    let exe = dir.join("runner.exe");
    let data = dir.join("data");
    let games = dir.join("games");
    let stop = dir.join("stop");
    let spec = StartupLaunchSpec {
        runner_exe: &exe,
        data_root: &data,
        games_dir: &games,
        stop_file: &stop,
        with_ll_hooks: true,
    };
    let text = render_startup_script(&spec).expect("render");
    assert!(text.contains("start \"\" /min"));
    assert!(text.contains("--serve-pipe"));
    assert!(text.contains("--games-dir"));
    assert!(text.contains("--stop-file"));
    assert!(text.contains("--with-ll-hooks"));
    assert!(!text.contains("schtasks"));
    assert!(!text.contains("Register-ScheduledTask"));
    assert_eq!(
        startup_script_path(&dir)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default(),
        "maelstrom-rust-tray.cmd"
    );
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn command_interpreter_metacharacters_are_refused() {
    let dir = scratch();
    let bad = StartupLaunchSpec {
        runner_exe: Path::new("runner%.exe"),
        data_root: &dir,
        games_dir: &dir,
        stop_file: &dir,
        with_ll_hooks: false,
    };
    assert!(render_startup_script(&bad).is_err());
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn install_is_idempotent_and_refuses_differing_scripts() {
    let dir = scratch();
    let exe = dir.join("runner.exe");
    let data = dir.join("data");
    let games = dir.join("games");
    let stop = dir.join("stop");
    let startup = dir.join("startup");
    let clean = StartupLaunchSpec {
        runner_exe: &exe,
        data_root: &data,
        games_dir: &games,
        stop_file: &stop,
        with_ll_hooks: false,
    };

    let (path, first) = install_startup_script(&startup, &clean, false).expect("install");
    assert_eq!(first, StartupInstallOutcome::Installed);
    assert!(startup_script_matches(
        &path,
        &render_startup_script(&clean).expect("render")
    ));

    let (_, second) = install_startup_script(&startup, &clean, false).expect("idempotent");
    assert_eq!(second, StartupInstallOutcome::AlreadyIdentical);

    let different = StartupLaunchSpec {
        with_ll_hooks: true,
        ..clean
    };
    assert!(install_startup_script(&startup, &different, false).is_err());
    let (_, replaced) = install_startup_script(&startup, &different, true).expect("replace");
    assert_eq!(replaced, StartupInstallOutcome::Installed);
    assert!(startup_script_matches(
        &path,
        &render_startup_script(&different).expect("render")
    ));
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
