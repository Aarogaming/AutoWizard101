//! Repository text gates: the Rust counterparts of `tools/check_text_encoding.py` and
//! `tools/check_response_format.py`. Both only read.
//!
//! The encoding gate fails on tracked text files that are not UTF-8 or that carry mojibake. The
//! response gate checks Markdown that opts into the 5W1H plus before/during/after layout. A file
//! list or file that cannot be read is an error. Unlike the Python checker, the encoding gate reads
//! `git ls-files -z`, so a non-ASCII path is checked instead of skipped, and refuses to run without
//! a file list.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extensions (or whole file names, for dotfiles) inspected by the encoding gate.
const TEXT_NAMES: [&str; 22] = [
    ".md",
    ".py",
    ".cs",
    ".json",
    ".txt",
    ".yml",
    ".yaml",
    ".ps1",
    ".cmd",
    ".sh",
    ".toml",
    ".cfg",
    ".sql",
    ".xml",
    ".html",
    ".js",
    ".css",
    ".rs",
    ".csv",
    ".ini",
    ".gitignore",
    ".gitattributes",
];
/// Vendored upstream and tracked junk: reported, never rewritten by this repository.
const EXCLUDED_PREFIXES: [&str; 2] = [
    "ProjectMaelstrom/ProjectMaelstrom/Scripts/Library/",
    "ProjectMaelstrom/tmp_master/",
];
/// Labels every `## R<n>` section of a marked document must carry in bold.
const LABELS: [&str; 9] = [
    "Who", "What", "When", "Where", "Why", "How", "Before", "During", "After",
];
/// Directories the response gate never enters.
const SKIP_DIRS: [&str; 5] = [".git", "target", "node_modules", "private", ".local"];
/// The opt-in marker must appear within this many leading lines.
const MARKER_LINES: usize = 5;

/// What the encoding gate found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EncodingReport {
    /// `(path, reason)` for every violation.
    pub violations: Vec<(String, String)>,
    /// Excluded files that are not UTF-8.
    pub excluded: Vec<String>,
    pub inspected: usize,
}

/// A command run in `cwd` without any inherited `GIT_*` variable. A git hook exports its own index
/// and work tree, which would otherwise redirect a command aimed at another checkout.
pub fn isolated(program: &str, cwd: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(cwd);
    // ALLOWED_AMBIENT: only to take those variables away from the child.
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command
}

/// Tracked paths of the repository at `root`.
pub fn tracked_files(root: &Path) -> Result<Vec<String>, String> {
    let done = isolated("git", root)
        .args(["ls-files", "-z"])
        .output()
        .map_err(|e| format!("run git ls-files: {e}"))?;
    if !done.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    let names: Vec<String> = done
        .stdout
        .split(|&b| b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect();
    if names.is_empty() {
        return Err(String::from("git ls-files listed nothing"));
    }
    Ok(names)
}

fn is_text_name(name: &str) -> bool {
    let path = Path::new(name);
    let extension = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    let file = path.file_name().map(|f| f.to_string_lossy());
    TEXT_NAMES
        .iter()
        .any(|known| extension.as_deref() == Some(*known) || file.as_deref() == Some(*known))
}

/// `(label, lead character, what must follow it)` for one kind of mis-decoded text.
type Kind = (&'static str, char, fn(char) -> bool);

/// The first kind of mis-decoded text present, with its character offset.
fn mojibake(text: &str) -> Option<(&'static str, usize)> {
    // A lead character left behind by decoding UTF-8 as a single-byte code page, then what follows.
    let kinds: [Kind; 4] = [
        ("replacement character", '\u{fffd}', |_| true),
        ("mangled em/en dash or quote", '\u{e2}', |c| c == '\u{20ac}'),
        ("mangled latin-1 sequence", '\u{c3}', |c| {
            matches!(
                c,
                '\u{a0}'
                    ..='\u{bf}'
                        | '\u{2013}'
                        | '\u{2014}'
                        | '\u{2018}'
                        | '\u{2019}'
                        | '\u{201c}'
                        | '\u{201d}'
                        | '\u{2020}'
            )
        }),
        ("mangled middle dot or punctuation", '\u{c2}', |c| {
            matches!(c, '\u{a0}'..='\u{bf}')
        }),
    ];
    let chars: Vec<char> = text.chars().collect();
    kinds.iter().find_map(|(label, lead, follows)| {
        (0..chars.len())
            .find(|&i| {
                chars[i] == *lead
                    && (*lead == '\u{fffd}' || chars.get(i + 1).is_some_and(|&c| follows(c)))
            })
            .map(|at| (*label, at))
    })
}

/// Checks the listed files under `root`. A listed file that is absent (deleted but still tracked)
/// is skipped; any other read failure is a violation.
pub fn scan_encoding(root: &Path, names: &[String]) -> EncodingReport {
    let mut report = EncodingReport::default();
    for name in names.iter().filter(|n| is_text_name(n)) {
        let raw = match fs::read(root.join(name)) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                report
                    .violations
                    .push((name.clone(), format!("cannot read: {e}")));
                continue;
            }
        };
        report.inspected += 1;
        let excluded = EXCLUDED_PREFIXES.iter().any(|p| name.starts_with(p));
        match std::str::from_utf8(&raw) {
            Err(_) if excluded => report.excluded.push(name.clone()),
            Err(e) => report.violations.push((
                name.clone(),
                format!("invalid utf-8 at byte {}", e.valid_up_to()),
            )),
            Ok(_) if excluded => {}
            Ok(text) => {
                if let Some((label, at)) = mojibake(text) {
                    report
                        .violations
                        .push((name.clone(), format!("{label} at offset {at}")));
                }
            }
        }
    }
    report
}

/// True when the opt-in marker appears near the top.
fn is_marked(text: &str) -> bool {
    let head: Vec<&str> = text.lines().take(MARKER_LINES).collect();
    head.join("\n").split("<!--").skip(1).any(|rest| {
        rest.trim_start()
            .strip_prefix("response-format:")
            .and_then(|rest| rest.trim_start().strip_prefix("5w1h-bda"))
            .is_some_and(|rest| rest.trim_start().starts_with("-->"))
    })
}

fn ends_word(rest: &str) -> bool {
    !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_')
}

/// True for a `## R<number>` heading.
fn opens_response(line: &str) -> bool {
    line.strip_prefix("## R").is_some_and(|rest| {
        let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        after.len() < rest.len() && ends_word(after)
    })
}

/// One warning per problem in a marked document.
pub fn check_response_text(text: &str) -> Vec<String> {
    let starts: Vec<usize> = text
        .split_inclusive('\n')
        .scan(0usize, |at, line| {
            let start = *at;
            *at += line.len();
            Some((start, line))
        })
        .filter(|(_, line)| opens_response(line))
        .map(|(start, _)| start)
        .collect();
    if starts.is_empty() {
        return vec![String::from(
            "marked file has no '## R<n>' response sections",
        )];
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    starts
        .iter()
        .zip(ends)
        .filter_map(|(&start, end)| {
            let body = &text[start..end];
            let missing: Vec<&str> = LABELS
                .into_iter()
                .filter(|label| {
                    !body.match_indices(label).any(|(at, _)| {
                        body[..at].ends_with("**") && ends_word(&body[at + label.len()..])
                    })
                })
                .collect();
            let title = body.lines().next().unwrap_or("").trim();
            (!missing.is_empty()).then(|| format!("{title}: missing {}", missing.join(", ")))
        })
        .collect()
}

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let kind = entry.file_type().map_err(|e| format!("file type: {e}"))?;
        let path = entry.path();
        if kind.is_dir() {
            if !SKIP_DIRS.iter().any(|skip| entry.file_name() == *skip) {
                markdown_files(&path, out)?;
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            out.push(path);
        }
    }
    Ok(())
}

/// `(marked files, warnings)` for every Markdown file under `root`.
pub fn check_responses(root: &Path) -> Result<(usize, Vec<String>), String> {
    let mut files = Vec::new();
    markdown_files(root, &mut files)?;
    files.sort();
    let mut marked = 0;
    let mut warnings = Vec::new();
    for path in files {
        let raw = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let text = String::from_utf8_lossy(&raw);
        if !is_marked(&text) {
            continue;
        }
        marked += 1;
        let name = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        warnings.extend(
            check_response_text(&text)
                .into_iter()
                .map(|warning| format!("{name}: {warning}")),
        );
    }
    Ok((marked, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKER: &str = "<!-- response-format: 5w1h-bda -->\n";

    fn complete() -> String {
        LABELS.map(|label| format!("**{label}.** text. ")).concat()
    }

    fn fixture(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("textgate-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("mkdir fixture");
        root
    }

    #[test]
    fn response_sections_must_carry_every_label() {
        let good = format!("{MARKER}# Title\n\n## R1. Topic\n\n{}\n", complete());
        assert!(check_response_text(&good).is_empty());
        let bad = format!(
            "{MARKER}## R1. Good\n{}\n## R2. Bad\n**Who.** a. **What.** b. **Beforehand** c.\n",
            complete()
        );
        let found = check_response_text(&bad);
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with("## R2. Bad: missing When"));
        assert!(found[0].ends_with("Before, During, After"));
        let empty = check_response_text(&format!("{MARKER}# Title\n## Rx\n"));
        assert!(empty[0].contains("no '## R<n>'"));
        assert!(is_marked(MARKER));
        assert!(!is_marked(&format!("{}{MARKER}", "\n".repeat(10))));
    }

    #[test]
    fn unmarked_and_skipped_documents_are_ignored() {
        let root = fixture("response");
        fs::write(root.join("plain.md"), "## R1. Bad\n**Who.** a.\n").expect("write");
        fs::create_dir_all(root.join("private")).expect("mkdir");
        fs::write(root.join("private/note.md"), format!("{MARKER}# empty\n")).expect("write");
        assert_eq!(check_responses(&root), Ok((0, Vec::new())));
        fs::write(
            root.join("report.MD"),
            format!("{MARKER}## R1. Bad\n**Who.** a.\n"),
        )
        .expect("write");
        let (marked, warnings) = check_responses(&root).expect("scan");
        assert_eq!((marked, warnings.len()), (1, 1));
        assert!(warnings[0].starts_with("report.MD: ## R1. Bad: missing"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn broken_encoding_is_reported_and_vendored_files_only_listed() {
        let root = fixture("encoding");
        let vendored = "ProjectMaelstrom/tmp_master/x.md";
        fs::create_dir_all(root.join("ProjectMaelstrom/tmp_master")).expect("mkdir");
        fs::write(root.join(vendored), b"raw \x96 dash").expect("write");
        fs::write(root.join("broken.md"), b"valid utf-8 \x96 raw cp1252 dash").expect("write");
        fs::write(root.join("dash.rs"), "a \u{e2}\u{20ac}\u{201d} b").expect("write");
        fs::write(root.join("dot.json"), "x \u{c2}\u{b7} y").expect("write");
        fs::write(root.join(".gitignore"), "caf\u{c3}\u{a9}").expect("write");
        fs::write(root.join("fine.md"), "caf\u{e9} \u{2014} \u{c3} alone").expect("write");
        fs::write(root.join("blob.bin"), b"\xff").expect("write");
        let names: Vec<String> = [
            "broken.md",
            "dash.rs",
            "dot.json",
            ".gitignore",
            "fine.md",
            "blob.bin",
            "gone.md",
            vendored,
        ]
        .map(String::from)
        .to_vec();
        let report = scan_encoding(&root, &names);
        let found: Vec<&str> = report.violations.iter().map(|v| v.1.as_str()).collect();
        assert_eq!(
            found,
            [
                "invalid utf-8 at byte 12",
                "mangled em/en dash or quote at offset 2",
                "mangled middle dot or punctuation at offset 2",
                "mangled latin-1 sequence at offset 3",
            ]
        );
        assert_eq!(report.excluded, [vendored]);
        assert_eq!(report.inspected, 6);
        assert!(tracked_files(&root.join("missing")).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_repository_passes_both_text_gates() {
        let root = crate::repo_root().expect("repo root");
        let report = scan_encoding(&root, &tracked_files(&root).expect("tracked"));
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert!(report.inspected > 1000);
        let (_, warnings) = check_responses(&root).expect("responses");
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}
