#![windows_subsystem = "windows"]
//! Optional Rust preview; native Maelstrom remains the application and input owner.
//!
//! Accepts an optional `--data-root <DIR>` (or `--data-root=<DIR>`, or single positional `<DIR>`)
//! so launching against an existing resident host binds `<DIR>/studio-pending-step.toml` on
//! startup and recovers any unresolved keyed step or reconciliation hold (`P-25`).

//! Open the Operations tab with `MAELSTROM_OPERATIONS_ROOTS` set to a platform-separated
//! list of checkout paths and `MAELSTROM_OPERATIONS_REPORT` set to a retained Devtools
//! workspace-cards v1 JSON file. Reading a card requires no host or game attachment.

use std::path::PathBuf;

/// Extracts an optional host data-root path from CLI arguments (excluding argv[0]).
fn parse_preview_data_root(args: &[String]) -> Option<PathBuf> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--data-root" {
            let next = iter.next()?.trim();
            return (!next.is_empty()).then(|| PathBuf::from(next));
        }
        if let Some(rest) = arg.strip_prefix("--data-root=") {
            let trimmed = rest.trim();
            return (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
        }
        if !arg.starts_with('-') && !arg.trim().is_empty() {
            return Some(PathBuf::from(arg.trim()));
        }
    }
    None
}

// OS worker creation belongs to the application bootstrap, never the pane library.
fn start_operations_read(job: Box<dyn FnOnce() + Send>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("operations-read".into())
        .spawn(job)
        .map(|_| ())
        .map_err(|_| "Cannot start Operations reader".into())
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_root = parse_preview_data_root(&args);
    let operations_roots = std::env::var_os("MAELSTROM_OPERATIONS_ROOTS")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let operations_report = std::env::var_os("MAELSTROM_OPERATIONS_REPORT").map(PathBuf::from);
    let mut options = eframe::NativeOptions::default();
    if let Some(icon) = maelstrom_ide::application_icon() {
        options.viewport = options.viewport.with_icon(icon);
    }
    eframe::run_native(
        "Maelstrom · Rust preview (read-only host observer)",
        options,
        Box::new(move |_| {
            let mut app = match data_root.as_deref() {
                Some(root) => maelstrom_ide::MaelstromIdeApp::with_data_root(root),
                None => maelstrom_ide::MaelstromIdeApp::new(),
            };
            app.configure_operations(operations_roots, operations_report, start_operations_read);
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::parse_preview_data_root;
    use std::path::PathBuf;

    #[test]
    fn parses_optional_data_root_flag_or_positional_argument() {
        assert_eq!(parse_preview_data_root(&[]), None);
        assert_eq!(
            parse_preview_data_root(&["--data-root".into(), "C:\\maelstrom\\data".into()]),
            Some(PathBuf::from("C:\\maelstrom\\data"))
        );
        assert_eq!(
            parse_preview_data_root(&["--data-root=C:\\maelstrom\\data".into()]),
            Some(PathBuf::from("C:\\maelstrom\\data"))
        );
        assert_eq!(
            parse_preview_data_root(&["C:\\maelstrom\\data".into()]),
            Some(PathBuf::from("C:\\maelstrom\\data"))
        );
        assert_eq!(parse_preview_data_root(&["--data-root".into()]), None);
        assert_eq!(parse_preview_data_root(&["--unknown-flag".into()]), None);
    }
}
