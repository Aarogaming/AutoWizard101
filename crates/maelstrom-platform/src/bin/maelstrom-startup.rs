//! `maelstrom-startup`: installs a per-user Startup-folder launcher for the Rust host.
//!
//! Bootstrap-only ambient authority: this binary reads `APPDATA` to locate the current user's
//! Startup folder and writes one `.cmd` file. It never uses Windows Task Scheduler, never launches
//! a process, and never touches W101, capture, input or the game client. The library helper in
//! `tray_host` is injected with paths so it remains pure and testable.

use maelstrom_platform::tray_host::{
    install_startup_script, StartupInstallOutcome, StartupLaunchSpec,
};
use std::path::{Path, PathBuf};

fn usage() -> String {
    String::from(
        "usage: maelstrom-startup --install <data_root> <runner_exe> <games_dir> <stop_file> \
[--startup-dir DIR] [--with-ll-hooks] [--replace]",
    )
}

fn installed_startup_dir() -> Result<PathBuf, String> {
    if !cfg!(windows) {
        return Err(String::from("Startup-folder launcher is Windows-only"));
    }
    let appdata = std::env::var_os("APPDATA")
        .ok_or_else(|| String::from("APPDATA is not set; cannot resolve Startup folder"))?;
    Ok(Path::new(&appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("--install") {
        eprintln!("{}", usage());
        std::process::exit(2);
    }
    let mut positional: Vec<&String> = Vec::new();
    let mut explicit_startup_dir: Option<PathBuf> = None;
    let mut with_ll_hooks = false;
    let mut replace = false;
    let mut index = 1usize;
    while index < args.len() {
        match args[index].as_str() {
            "--with-ll-hooks" => with_ll_hooks = true,
            "--replace" => replace = true,
            "--startup-dir" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("--startup-dir needs DIR"));
                match value {
                    Ok(value) => explicit_startup_dir = Some(PathBuf::from(value)),
                    Err(err) => {
                        eprintln!("ERROR: {err}");
                        std::process::exit(2);
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("ERROR: unexpected argument '{other}'\n{}", usage());
                std::process::exit(2);
            }
            other => {
                let _ = other;
                positional.push(&args[index]);
            }
        }
        index += 1;
    }
    if positional.len() != 4 {
        eprintln!("ERROR: expected 4 paths\n{}", usage());
        std::process::exit(2);
    }
    let data_root = Path::new(positional[0]);
    let runner_exe = Path::new(positional[1]);
    let games_dir = Path::new(positional[2]);
    let stop_file = Path::new(positional[3]);
    if !runner_exe.is_file() {
        eprintln!(
            "ERROR: runner executable not found: {}",
            runner_exe.display()
        );
        std::process::exit(2);
    }
    let startup_dir = match explicit_startup_dir {
        Some(dir) => dir,
        None => match installed_startup_dir() {
            Ok(dir) => dir,
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        },
    };
    let spec = StartupLaunchSpec {
        runner_exe,
        data_root,
        games_dir,
        stop_file,
        with_ll_hooks,
    };
    let outcome = install_startup_script(&startup_dir, &spec, replace);
    match outcome {
        Ok((path, verdict)) => {
            let installed = verdict == StartupInstallOutcome::Installed;
            let receipt = serde_json::json!({
                "schema_version": 1,
                "launcher": "per-user-startup-folder",
                "scheduler": "none",
                "script": path.to_string_lossy(),
                "outcome": if installed { "installed" } else { "already_identical" },
                "with_ll_hooks": with_ll_hooks,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&receipt).unwrap_or_default()
            );
        }
        Err(err) => {
            eprintln!("ERROR: {err}");
            std::process::exit(1);
        }
    }
}
