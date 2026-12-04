#![windows_subsystem = "windows"]
//! Optional Rust preview; native Maelstrom remains the application and input owner.
//!
//! Accepts an optional `--data-root <DIR>` (or `--data-root=<DIR>`, or single positional `<DIR>`)
//! so launching against an existing resident host binds `<DIR>/studio-pending-step.toml` on
//! startup and recovers any unresolved keyed step or reconciliation hold (`P-25`).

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

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_root = parse_preview_data_root(&args);
    eframe::run_native(
        "Maelstrom · Rust preview (read-only host observer)",
        eframe::NativeOptions::default(),
        Box::new(move |_| {
            let app = match data_root.as_deref() {
                Some(root) => maelstrom_ide::MaelstromIdeApp::with_data_root(root),
                None => maelstrom_ide::MaelstromIdeApp::new(),
            };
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
