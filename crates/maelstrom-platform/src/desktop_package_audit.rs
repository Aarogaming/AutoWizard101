//! `desktop_package_audit`: Pure-Rust read-only audit of the portable desktop build script's
//! explicit `tools/$name` copy list (`tools/check_desktop_package.py` counterpart).
//!
//! Parses a PowerShell build script (by default `scripts/build_desktop.ps1`) without editing it,
//! verifies every listed tool exists as a regular file under `<root>/tools/`, and reports which
//! required offline authoring/check tools are absent from the package list along with their
//! rationale. Never mutates scripts, never copies files, and never invokes external processes.
//!
//! Fails closed on unreadable or oversized scripts (> 4 MiB), missing `tools/$name` loops, empty
//! Python tool lists, path-escaping tool names, or unrecognized/duplicate/valueless CLI arguments.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Maximum PowerShell build script size read by the audit (4 MiB bound against runaway inputs).
pub const MAX_BUILD_SCRIPT_BYTES: u64 = 4 * 1024 * 1024;

/// Number of Unicode scalar values after the `foreach (...)` header scanned for `"tools/$name"`,
/// matching Python `tools/check_desktop_package.py`.
const LOOP_BODY_LOOKAHEAD_CHARS: usize = 200;

/// Audit note emitted in every report, matching `tools/check_desktop_package.py`.
pub const AUDIT_NOTE: &str = "read-only audit; packaging owner decides additions";

/// Tools required for the packaged offline authoring/check flow, sorted by filename.
/// Research-only tools are intentionally excluded from this list.
pub const REQUIRED_PACKAGED_TOOLS: &[(&str, &str)] = &[
    (
        "catalog_parity_map.py",
        "native/MCP ID map used by the parity gate",
    ),
    (
        "check_catalog_parity.py",
        "catalog diff used by the parity gate",
    ),
    (
        "check_core_pack_contract_gates.py",
        "G2 acceptance gate runner",
    ),
    ("check_project_board.py", "board validation"),
    ("pack_authoring_flow.py", "navigable authoring flow (G11)"),
    (
        "post_patch_gate.py",
        "one-command offline post-patch evidence",
    ),
];

/// Required packaged tool that is absent from the audited build script's copy list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbsentRequiredTool {
    /// Filename of the missing required tool.
    pub tool: String,
    /// Human-readable reason the tool is required in the package.
    pub reason: String,
}

/// Structured audit report matching the JSON schema of `tools/check_desktop_package.py`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopPackageAuditReport {
    /// Wire schema version (always `1`).
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    /// Audited PowerShell script path as passed by the caller.
    pub script: String,
    /// Sorted, deduplicated filenames listed in the script's `tools/$name` copy loop.
    pub packaged_tools: Vec<String>,
    /// Listed tool filenames that do not exist as regular files under `<root>/tools/`.
    pub missing_files: Vec<String>,
    /// Entries from [`REQUIRED_PACKAGED_TOOLS`] absent from `packaged_tools`.
    pub absent_required: Vec<AbsentRequiredTool>,
    /// Advisory read-only audit note.
    pub note: String,
}

impl DesktopPackageAuditReport {
    /// Returns `true` when every listed tool exists on disk and all required tools are packaged.
    pub fn passed(&self) -> bool {
        self.missing_files.is_empty() && self.absent_required.is_empty()
    }
}

/// Validated CLI arguments for `maelstrom-runner --check-desktop-package`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopPackageAuditArgs {
    /// Repository root containing `tools/` (and default `scripts/build_desktop.ps1`).
    pub repo_root: PathBuf,
    /// Build script path to inspect.
    pub script_path: PathBuf,
}

/// Strictly parses `maelstrom-runner --check-desktop-package [--script <PATH>] [--root <PATH>]`.
///
/// Refuses leading arguments before `--check-desktop-package`, unknown flags, duplicate flags,
/// missing flag values, or extra positional arguments so no caller option is ever silently ignored.
pub fn parse_desktop_package_audit_args(
    args: &[String],
    default_root: &Path,
) -> Result<DesktopPackageAuditArgs, String> {
    if args.first().map(String::as_str) != Some("--check-desktop-package") {
        return Err(String::from(
            "--check-desktop-package must be the first argument",
        ));
    }

    let mut script_path: Option<PathBuf> = None;
    let mut repo_root: Option<PathBuf> = None;

    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--script" => {
                if script_path.is_some() {
                    return Err(String::from("duplicate --script argument"));
                }
                let Some(value) = args.get(idx + 1) else {
                    return Err(String::from("--script requires a file path"));
                };
                if value.is_empty() || value.starts_with("--") {
                    return Err(format!("--script requires a file path, got '{value}'"));
                }
                script_path = Some(PathBuf::from(value));
                idx += 2;
            }
            "--root" => {
                if repo_root.is_some() {
                    return Err(String::from("duplicate --root argument"));
                }
                let Some(value) = args.get(idx + 1) else {
                    return Err(String::from("--root requires a directory path"));
                };
                if value.is_empty() || value.starts_with("--") {
                    return Err(format!("--root requires a directory path, got '{value}'"));
                }
                repo_root = Some(PathBuf::from(value));
                idx += 2;
            }
            other => {
                return Err(format!(
                    "unexpected argument '{other}' for --check-desktop-package"
                ));
            }
        }
    }

    let resolved_root = repo_root.unwrap_or_else(|| default_root.to_path_buf());
    let resolved_script =
        script_path.unwrap_or_else(|| resolved_root.join("scripts").join("build_desktop.ps1"));
    Ok(DesktopPackageAuditArgs {
        repo_root: resolved_root,
        script_path: resolved_script,
    })
}

/// Extracts the sorted, deduplicated filenames from the first PowerShell
/// `foreach ($name in @(...))` loop whose body references `tools/$name`.
pub fn parse_packaged_tools_from_script_text(text: &str) -> Result<Vec<String>, String> {
    let mut search_from = 0usize;
    let mut matched_inner: Option<&str> = None;

    while let Some(rel_pos) = text[search_from..].find("foreach") {
        let start = search_from + rel_pos;
        // Advance past "foreach" for the next scan even if this match fails.
        search_from = start + "foreach".len();

        // Match `foreach\s*\(\s*\$name\s+in\s+@\(([^)]*)\)\s*\)`
        let Some((inner, header_end)) = parse_foreach_name_array_header(text, start) else {
            continue;
        };

        let lookahead: String = text[header_end..]
            .chars()
            .take(LOOP_BODY_LOOKAHEAD_CHARS)
            .collect();
        if lookahead.contains("tools/$name") {
            matched_inner = Some(inner);
            break;
        }
    }

    let Some(inner) = matched_inner else {
        return Err(String::from(
            "explicit tools/$name copy list not found in build script",
        ));
    };

    let mut names = BTreeSet::new();
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            let start = i + 1;
            if let Some(rel_end) = inner[start..].find('\'') {
                let end = start + rel_end;
                let item = &inner[start..end];
                if !item.is_empty() {
                    names.insert(item.to_string());
                }
                i = end + 1;
                continue;
            } else {
                break;
            }
        }
        i += 1;
    }

    let sorted: Vec<String> = names.into_iter().collect();
    if !sorted.iter().any(|name| name.ends_with(".py")) {
        return Err(String::from("tool list contains no Python tools"));
    }
    Ok(sorted)
}

/// Resolves the default repository root when invoked without `--root`.
///
/// Prefers `cwd` when `<cwd>/tools` exists (matching normal repo-root invocations); otherwise
/// walks `exe_path` ancestors for a directory containing both `tools` and `scripts` (matching
/// `tools/check_desktop_package.py` resolving relative to its own location even when invoked from
/// a subdirectory), falling back to `cwd`.
pub fn resolve_default_repo_root(cwd: &Path, exe_path: Option<&Path>) -> PathBuf {
    if cwd.join("tools").is_dir() {
        return cwd.to_path_buf();
    }
    if let Some(exe) = exe_path {
        for ancestor in exe.ancestors() {
            if ancestor.join("tools").is_dir() && ancestor.join("scripts").is_dir() {
                return ancestor.to_path_buf();
            }
        }
    }
    cwd.to_path_buf()
}

/// Audits `script_path` against `<repo_root>/tools/` and returns a [`DesktopPackageAuditReport`].
pub fn audit_desktop_package(
    repo_root: &Path,
    script_path: &Path,
) -> Result<DesktopPackageAuditReport, String> {
    let text = read_bounded_utf8(script_path, MAX_BUILD_SCRIPT_BYTES)?;
    let packaged_tools = parse_packaged_tools_from_script_text(&text)?;
    let tools_dir = repo_root.join("tools");

    let mut missing_files = Vec::new();
    for name in &packaged_tools {
        if !is_safe_local_tool_name(name) || !tools_dir.join(name).is_file() {
            missing_files.push(name.clone());
        }
    }

    let packaged_set: BTreeSet<&str> = packaged_tools.iter().map(String::as_str).collect();
    let mut absent_required = Vec::new();
    for &(tool, reason) in REQUIRED_PACKAGED_TOOLS {
        if !packaged_set.contains(tool) {
            absent_required.push(AbsentRequiredTool {
                tool: tool.to_string(),
                reason: reason.to_string(),
            });
        }
    }

    Ok(DesktopPackageAuditReport {
        schema_version: 1,
        script: script_path.to_string_lossy().into_owned(),
        packaged_tools,
        missing_files,
        absent_required,
        note: AUDIT_NOTE.to_string(),
    })
}

fn read_bounded_utf8(path: &Path, limit: u64) -> Result<String, String> {
    let file =
        File::open(path).map_err(|err| format!("cannot open '{}': {err}", path.display()))?;
    let mut buf = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|err| format!("cannot read '{}': {err}", path.display()))?;
    if (buf.len() as u64) > limit {
        return Err(format!(
            "build script '{}' exceeds {limit}-byte limit",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|err| {
        format!(
            "build script '{}' is not valid UTF-8: {err}",
            path.display()
        )
    })
}

fn is_safe_local_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
}

fn parse_foreach_name_array_header(text: &str, foreach_start: usize) -> Option<(&str, usize)> {
    let mut pos = foreach_start + "foreach".len();
    pos = skip_ws(text, pos);
    pos = consume_literal(text, pos, "(")?;
    pos = skip_ws(text, pos);
    pos = consume_literal(text, pos, "$name")?;
    let after_ws1 = skip_ws(text, pos);
    if after_ws1 == pos {
        return None;
    }
    pos = consume_literal(text, after_ws1, "in")?;
    let after_ws2 = skip_ws(text, pos);
    if after_ws2 == pos {
        return None;
    }
    pos = consume_literal(text, after_ws2, "@(")?;
    let inner_start = pos;
    let rel_close = text[inner_start..].find(')')?;
    let inner_end = inner_start + rel_close;
    let inner = &text[inner_start..inner_end];
    pos = inner_end + 1;
    pos = skip_ws(text, pos);
    pos = consume_literal(text, pos, ")")?;
    Some((inner, pos))
}

fn skip_ws(text: &str, mut pos: usize) -> usize {
    for ch in text[pos..].chars() {
        if ch.is_whitespace() {
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    pos
}

fn consume_literal(text: &str, pos: usize, literal: &str) -> Option<usize> {
    if text[pos..].starts_with(literal) {
        Some(pos + literal.len())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo_root_from_manifest() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
    }

    fn make_temp_dir(label: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let unique = format!("maelstrom_pkg_audit_{label}_{}_{seq}", std::process::id(),);
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn arg_parser_enforces_position_and_refuses_unknown_duplicate_or_valueless_args() {
        let root = Path::new(".");
        let default_parsed =
            parse_desktop_package_audit_args(&["--check-desktop-package".to_string()], root)
                .unwrap();
        assert_eq!(default_parsed.repo_root, PathBuf::from("."));
        assert_eq!(
            default_parsed.script_path,
            PathBuf::from(".").join("scripts").join("build_desktop.ps1")
        );

        let custom = parse_desktop_package_audit_args(
            &[
                "--check-desktop-package".to_string(),
                "--root".to_string(),
                "custom_root".to_string(),
                "--script".to_string(),
                "custom.ps1".to_string(),
            ],
            root,
        )
        .unwrap();
        assert_eq!(custom.repo_root, PathBuf::from("custom_root"));
        assert_eq!(custom.script_path, PathBuf::from("custom.ps1"));

        // Leading argument refused
        let err = parse_desktop_package_audit_args(
            &["extra".to_string(), "--check-desktop-package".to_string()],
            root,
        )
        .unwrap_err();
        assert!(err.contains("first argument"), "unexpected err: {err}");

        // Unknown flag refused
        let err = parse_desktop_package_audit_args(
            &[
                "--check-desktop-package".to_string(),
                "--scritp".to_string(),
                "a.ps1".to_string(),
            ],
            root,
        )
        .unwrap_err();
        assert!(err.contains("unexpected argument"), "unexpected err: {err}");

        // Valueless --script refused
        let err = parse_desktop_package_audit_args(
            &[
                "--check-desktop-package".to_string(),
                "--script".to_string(),
            ],
            root,
        )
        .unwrap_err();
        assert!(err.contains("--script requires"), "unexpected err: {err}");

        // Duplicate --script refused
        let err = parse_desktop_package_audit_args(
            &[
                "--check-desktop-package".to_string(),
                "--script".to_string(),
                "a.ps1".to_string(),
                "--script".to_string(),
                "b.ps1".to_string(),
            ],
            root,
        )
        .unwrap_err();
        assert!(err.contains("duplicate --script"), "unexpected err: {err}");
    }

    #[test]
    fn parses_explicit_list_reports_gaps_missing_files_and_fails_closed_on_malformed_scripts() {
        let tmp = make_temp_dir("gaps");
        let tools_dir = tmp.join("tools");
        fs::create_dir_all(&tools_dir).unwrap();
        fs::write(tools_dir.join("game_packs.py"), "# stub\n").unwrap();
        fs::write(tools_dir.join("game_data.py"), "# stub\n").unwrap();

        // Script with earlier non-tools foreach loop (like ffmpeg) followed by tools/$name loop
        let script = tmp.join("build.ps1");
        fs::write(
            &script,
            "foreach ($name in @('ffmpeg.exe', 'ffprobe.exe')) {\n  Copy-Item $name\n}\n\
             $tools = Join-Path $release 'tools'\n\
             foreach ($name in @('game_packs.py', 'game_data.py', 'missing_tool.py', '../escape.py')) {\n\
               Copy-Item -LiteralPath (Join-Path $repo \"tools/$name\") -Destination $tools\n\
             }\n",
        )
        .unwrap();

        let report = audit_desktop_package(&tmp, &script).unwrap();
        assert_eq!(report.schema_version, 1);
        assert_eq!(
            report.packaged_tools,
            vec![
                "../escape.py",
                "game_data.py",
                "game_packs.py",
                "missing_tool.py"
            ]
        );
        assert_eq!(
            report.missing_files,
            vec!["../escape.py", "missing_tool.py"]
        );
        assert!(report
            .absent_required
            .iter()
            .any(|item| item.tool == "post_patch_gate.py"));
        assert!(!report.passed());

        // Missing loop fails closed
        let bad = tmp.join("bad.ps1");
        fs::write(&bad, "Write-Output 'no list'\n").unwrap();
        let err = audit_desktop_package(&tmp, &bad).unwrap_err();
        assert!(err.contains("tools/$name"), "unexpected err: {err}");

        // Non-Python list fails closed
        let no_py = tmp.join("no_py.ps1");
        fs::write(
            &no_py,
            "foreach ($name in @('README.txt')) {\n  Copy-Item (Join-Path $repo \"tools/$name\")\n}\n",
        )
        .unwrap();
        let err = audit_desktop_package(&tmp, &no_py).unwrap_err();
        assert!(err.contains("no Python tools"), "unexpected err: {err}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolves_repo_root_from_exe_ancestors_when_invoked_from_subdirectory() {
        let tmp = make_temp_dir("exe_root");
        let tools_dir = tmp.join("tools");
        let scripts_dir = tmp.join("scripts");
        let exe_dir = tmp.join("target").join("release");
        let sub_dir = tmp.join("subdir");
        fs::create_dir_all(&tools_dir).unwrap();
        fs::create_dir_all(&scripts_dir).unwrap();
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&sub_dir).unwrap();

        let fake_exe = exe_dir.join("maelstrom-runner.exe");
        // When cwd has no tools/, exe ancestors resolve to `tmp`.
        assert_eq!(resolve_default_repo_root(&sub_dir, Some(&fake_exe)), tmp);
        // When cwd already has tools/, cwd wins.
        assert_eq!(resolve_default_repo_root(&tmp, Some(&fake_exe)), tmp);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_build_desktop_script_passes_audit() {
        let root = repo_root_from_manifest();
        let script = root.join("scripts").join("build_desktop.ps1");
        let report = audit_desktop_package(&root, &script).unwrap();
        assert!(
            report
                .packaged_tools
                .iter()
                .any(|t| t == "game_pack_workshop.py"),
            "expected game_pack_workshop.py in packaged_tools"
        );
        assert!(
            report.missing_files.is_empty(),
            "missing_files: {:?}",
            report.missing_files
        );
        assert!(
            report.absent_required.is_empty(),
            "absent_required: {:?}",
            report.absent_required
        );
        assert!(report.passed());
    }
}
