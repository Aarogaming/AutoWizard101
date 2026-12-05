//! The local commit gate, run as `cargo xtask gate` and by the git hooks, which build it from the
//! committed `HEAD` (`.githooks/build-gate`) so uncommitted work cannot block or alter a commit.
//!
//! It checks a commit before it lands: `--head` or `--staged` build a throwaway checkout so other
//! agents' uncommitted files can neither break nor hide the result, `--auto` keeps only the areas a
//! staged change touches, and `--affected` narrows tests to what the change can reach. Any step that
//! cannot be run is a failure. Nothing here touches the game, installs anything or writes to the
//! repository, apart from the pass marker inside the git directory.
//!
//! The bridge-export, board, claim-evidence, response and encoding checks run inside this process
//! against the checkout, so they apply the rules of the gate that is running, not of the commit
//! under test.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::text_checks::isolated;
use crate::{board_checks, claim_checks, pack_reference_checks, text_checks};

pub const CHECKS: [&str; 9] = [
    "rust", "dotnet", "python", "abi", "board", "claims", "response", "packs", "encoding",
];
/// Where the C# cards that pack manifests depend on live.
const CARD_SOURCES: &str = "ProjectMaelstrom/ProjectMaelstrom/Utilities/";
/// The C# side of the bridge whose imports the `abi` check reads.
const BRIDGE_SOURCE: &str = "ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromRustBridge.cs";
/// Checks that share a build folder between runs and so take a lock.
const SHARED_BUILD_CHECKS: [&str; 2] = ["rust", "dotnet"];
const TEST_PROJECT: &str = "ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj";
const TESTS_PREFIX: &str = "ProjectMaelstrom/ProjectMaelstrom.Tests/";
/// A change to one of these can affect every crate.
const WORKSPACE_FILES: [&str; 3] = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"];
/// Above this many C# test classes a filter is no cheaper than the whole suite.
const MAX_TEST_CLASSES: usize = 80;
const CLI_TEST_CLASSES: [&str; 2] = ["MaelstromCliTests", "W101HeadingCliTests"];
/// How long a run waits for another run to release a shared build folder.
const LOCK_WAIT: Duration = Duration::from_secs(1800);
const LOCK_POLL: Duration = Duration::from_secs(1);
/// Failure output kept per check: distinct error lines, then the closing lines for context.
const MAX_FLAGGED: usize = 30;
const TAIL_LINES: usize = 6;
/// The four historical commits recorded before `--audit` became blocking (PROP-GOV-01). No commit
/// may be added.
const HISTORICAL_UNSTAMPED_EXEMPTIONS: [&str; 4] = [
    "b75d020af00671b636185d4451851685aaea4e7b",
    "32ca640fcef0fa4bb1e015c39069ec4b62a3cc8d",
    "ba2324a6d418ea6d89463b9a9a6c7b64dc124078",
    "e8f18cd3d9943925874a98bee3f75d2d4507e0f6",
];

/// Which tests a build check runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tests {
    /// Not narrowed and not full: Rust and C# only build; Python runs its whole suite.
    Default,
    /// Every test (`--full`, or a change that can reach everything).
    All,
    /// Only these packages, files or classes; empty means build only.
    Only(Vec<String>),
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Run(Vec<String>),
    /// Copies a built library into the checkout, where the C# tests load it.
    Copy {
        from: PathBuf,
        to: &'static str,
    },
}

type Environment = Vec<(&'static str, String)>;

fn run_step(words: &[&str]) -> Step {
    Step::Run(words.iter().map(|word| word.to_string()).collect())
}

/// The steps and extra environment of a build check; `None` for a check run in this process.
/// `restore` is set for a fresh checkout, which has no C# restore output yet.
fn commands(
    check: &str,
    tests: &Tests,
    out_dir: &Path,
    restore: bool,
) -> Option<(Vec<Step>, Environment)> {
    let out = |name: &str| out_dir.join(name).to_string_lossy().into_owned();
    match check {
        "rust" => {
            let verb: Vec<&str> = match tests {
                Tests::All => vec!["test", "--workspace", "--offline", "--no-fail-fast"],
                Tests::Only(packages) if !packages.is_empty() => {
                    let mut verb = vec!["test", "--offline", "--no-fail-fast"];
                    for package in packages {
                        verb.extend(["-p", package]);
                    }
                    verb
                }
                _ => vec!["check", "--workspace", "--offline", "--all-targets"],
            };
            // The GlassBox preflight builds only xtask, so it fails fast.
            let mut steps = vec![
                run_step(&[
                    "cargo",
                    "run",
                    "--quiet",
                    "--offline",
                    "-p",
                    "xtask",
                    "--",
                    "verify-glassbox",
                ]),
                run_step(&[&["cargo"], verb.as_slice()].concat()),
            ];
            if *tests == Tests::All {
                steps.push(run_step(&[
                    "cargo",
                    "test",
                    "-p",
                    "maelstrom-platform",
                    "--features",
                    "w101-builtin",
                    "--offline",
                    "--test",
                    "pure_rust_host_e2e",
                ]));
            }
            let env = vec![
                ("CARGO_BUILD_JOBS", String::from("2")),
                ("CARGO_TARGET_DIR", out("cargo-target")),
            ];
            Some((steps, env))
        }
        "dotnet" => {
            let output = format!(
                "-p:BaseOutputPath={}{}",
                out("dotnet-bin"),
                std::path::MAIN_SEPARATOR
            );
            let mut common: Vec<String> = [
                "-c",
                "Release",
                "--no-restore",
                "-m:1",
                "-p:UseSharedCompilation=false",
                "-warnaserror",
            ]
            .map(String::from)
            .to_vec();
            common.push(output);
            let run_tests = match tests {
                Tests::All => true,
                Tests::Only(classes) if !classes.is_empty() => {
                    let filter: Vec<String> = classes
                        .iter()
                        .map(|class| format!("FullyQualifiedName~.{class}."))
                        .collect();
                    common.extend([String::from("--filter"), filter.join("|")]);
                    true
                }
                _ => false,
            };
            let mut env = vec![("DOTNET_PROCESSOR_COUNT", String::from("2"))];
            let mut steps = Vec::new();
            if restore {
                steps.push(run_step(&["dotnet", "restore", TEST_PROJECT]));
            }
            if run_tests {
                // The FFI tests load the library from target/release; without it they cannot run.
                steps.push(run_step(&[
                    "cargo",
                    "build",
                    "-p",
                    "maelstrom-ffi",
                    "--release",
                    "--offline",
                ]));
                steps.push(Step::Copy {
                    from: out_dir.join("ffi-target/release/maelstrom_ffi.dll"),
                    to: "target/release/maelstrom_ffi.dll",
                });
                env.push(("CARGO_BUILD_JOBS", String::from("2")));
                env.push(("CARGO_TARGET_DIR", out("ffi-target")));
            }
            let verb = if run_tests { "test" } else { "build" };
            let mut last = vec![
                String::from("dotnet"),
                verb.into(),
                String::from(TEST_PROJECT),
            ];
            last.extend(common);
            steps.push(Step::Run(last));
            Some((steps, env))
        }
        "python" => {
            // Compiling first fails a syntax error in a script that no test imports.
            let mut steps = vec![run_step(&["python", "-m", "compileall", "-q", "tools"])];
            let discover = |pattern: &str| {
                run_step(&[
                    "python",
                    "-m",
                    "unittest",
                    "discover",
                    "-s",
                    "tools/tests",
                    "-p",
                    pattern,
                ])
            };
            let mut env = Vec::new();
            match tests {
                Tests::Only(files) => steps.extend(files.iter().map(|file| discover(file))),
                other => {
                    if *other == Tests::All {
                        // tools/mn_ffi.py loads the navigation library from target/debug.
                        steps.push(run_step(&[
                            "cargo",
                            "build",
                            "-p",
                            "maelstrom-navigation",
                            "--offline",
                        ]));
                        env.push(("CARGO_BUILD_JOBS", String::from("2")));
                        env.push(("CARGO_TARGET_DIR", String::from("target")));
                    }
                    steps.push(discover("test_*.py"));
                }
            }
            Some((steps, env))
        }
        _ => None,
    }
}

fn is_rust_area(path: &str) -> bool {
    path.starts_with("crates/")
        || path.starts_with(".githooks/")
        || path.starts_with("MaelstromNavigation/")
        || [
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "native-policy.toml",
            "tools/glassbox_baseline.json",
        ]
        .contains(&path)
}

fn is_dotnet_area(path: &str) -> bool {
    ["ProjectMaelstrom/", "MaelstromNavigation/", "games/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
        || [".cs", ".csproj", ".props", ".targets"]
            .iter()
            .any(|suffix| path.ends_with(suffix))
}

/// The checks a change to these repository paths needs (encoding always).
pub fn area_checks(changed: &[String]) -> Vec<&'static str> {
    let any = |test: &dyn Fn(&str) -> bool| changed.iter().any(|path| test(path));
    let mut checks = Vec::new();
    if any(&is_rust_area) {
        checks.push("rust");
    }
    if any(&|p| is_dotnet_area(p) || p.starts_with("crates/maelstrom-ffi/")) {
        checks.push("dotnet");
    }
    if any(&|p| p.starts_with("tools/") || p.ends_with(".py")) {
        checks.push("python");
    }
    if any(&|p| p == BRIDGE_SOURCE || p.starts_with("crates/maelstrom-ffi/")) {
        checks.push("abi");
    }
    if any(&|p| {
        p == "docs/coordination/claims.json"
            || p == "docs/coordination/workstreams.json"
            || p.starts_with("docs/coordination/results/")
    }) {
        checks.extend(["board", "claims", "response"]);
    }
    if any(&|p| {
        p.starts_with("games/")
            || p.starts_with(CARD_SOURCES)
            || p == pack_reference_checks::REGISTER
    }) {
        checks.push("packs");
    }
    checks.push("encoding");
    checks
}

/// `(package name, folders of the sibling crates it depends on by path)` from one manifest.
fn crate_dependencies(manifest: &Path) -> Result<(String, BTreeSet<String>), String> {
    let raw =
        fs::read_to_string(manifest).map_err(|e| format!("read {}: {e}", manifest.display()))?;
    let data: toml::Table = raw
        .parse()
        .map_err(|e| format!("parse {}: {e}", manifest.display()))?;
    let name = data
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{}: no package name", manifest.display()))?;
    let targets = data
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values().filter_map(toml::Value::as_table));
    let mut folders = BTreeSet::new();
    for table in std::iter::once(&data).chain(targets) {
        for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
            let specs = table.get(section).and_then(toml::Value::as_table);
            for spec in specs.into_iter().flat_map(|specs| specs.values()) {
                let path = spec.get("path").and_then(toml::Value::as_str);
                if let Some(sibling) = path.and_then(|path| path.strip_prefix("../")) {
                    folders.insert(sibling.trim_matches('/').to_string());
                }
            }
        }
    }
    Ok((name.to_string(), folders))
}

/// Packages to test: the changed crates and every crate that depends on them.
fn affected_rust(changed: &[String], root: &Path) -> Result<Tests, String> {
    if changed.iter().any(|p| {
        WORKSPACE_FILES.contains(&p.as_str()) || (p.ends_with(".rs") && !p.starts_with("crates/"))
    }) {
        return Ok(Tests::All);
    }
    let touched: BTreeSet<&str> = changed
        .iter()
        .filter_map(|p| {
            if p.starts_with(".githooks/") {
                return Some("xtask"); // its tests read the hooks that call it
            }
            Some(p.strip_prefix("crates/")?.split_once('/')?.0)
        })
        .collect();
    if touched.is_empty() {
        return Ok(Tests::Only(Vec::new()));
    }
    let listing = fs::read_dir(root.join("crates")).map_err(|e| format!("read crates: {e}"))?;
    let mut crates = BTreeMap::new();
    for entry in listing {
        let folder = entry.map_err(|e| format!("read crates: {e}"))?;
        let manifest = folder.path().join("Cargo.toml");
        if manifest.is_file() {
            let name = folder.file_name().to_string_lossy().into_owned();
            crates.insert(name, crate_dependencies(&manifest)?);
        }
    }
    if touched.iter().any(|folder| !crates.contains_key(*folder)) {
        return Ok(Tests::All); // a crate was added or removed
    }
    let mut affected: BTreeSet<String> = touched.iter().map(|f| f.to_string()).collect();
    loop {
        let dependants: Vec<String> = crates
            .iter()
            .filter(|(folder, (_, needs))| {
                !affected.contains(*folder) && !needs.is_disjoint(&affected)
            })
            .map(|(folder, _)| folder.clone())
            .collect();
        if dependants.is_empty() {
            break;
        }
        affected.extend(dependants);
    }
    if affected.len() == crates.len() {
        return Ok(Tests::All);
    }
    let mut names: Vec<String> = affected
        .iter()
        .filter_map(|folder| crates.get(folder).map(|(name, _)| name.clone()))
        .collect();
    names.sort();
    Ok(Tests::Only(names))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// True when the text imports `module` or names `module.py`.
fn mentions_module(text: &str, module: &str) -> bool {
    text.match_indices(module).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + module.len()..]);
        if before.ends_with(is_word) {
            return false;
        }
        let named_file = after
            .strip_prefix(".py")
            .is_some_and(|rest| !rest.starts_with(is_word));
        let head = before.trim_end();
        let imported = head.len() < before.len()
            && !after.starts_with(is_word)
            && ["import", "from"].iter().any(|keyword| {
                head.strip_suffix(keyword)
                    .is_some_and(|rest| !rest.ends_with(is_word))
            });
        named_file || imported
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Test files to run: changed tests plus tests that import a changed tool.
fn affected_python(changed: &[String], root: &Path) -> Result<Tests, String> {
    if changed.iter().any(|p| {
        p.starts_with("tools/fixtures/")
            || (p.starts_with("tools/tests/") && !file_name(p).starts_with("test_"))
    }) {
        return Ok(Tests::All);
    }
    let tests = root.join("tools/tests");
    let mut every = BTreeSet::new();
    if tests.is_dir() {
        for entry in fs::read_dir(&tests).map_err(|e| format!("read tools/tests: {e}"))? {
            let name = entry
                .map_err(|e| format!("read tools/tests: {e}"))?
                .file_name()
                .to_string_lossy()
                .into_owned();
            if name.starts_with("test_") && name.ends_with(".py") {
                every.insert(name);
            }
        }
    }
    let mut chosen: BTreeSet<String> = changed
        .iter()
        .filter(|p| p.starts_with("tools/tests/") && p.ends_with(".py"))
        .map(|p| file_name(p).to_string())
        .collect();
    let modules: Vec<&str> = changed
        .iter()
        .filter(|p| p.starts_with("tools/") && !p.starts_with("tools/tests/"))
        .filter_map(|p| file_name(p).strip_suffix(".py"))
        .collect();
    if !modules.is_empty() {
        for name in &every {
            let raw = fs::read(tests.join(name)).map_err(|e| format!("read {name}: {e}"))?;
            let text = String::from_utf8_lossy(&raw);
            if modules.iter().any(|module| mentions_module(&text, module)) {
                chosen.insert(name.clone());
            }
        }
    }
    chosen.retain(|name| tests.join(name).exists());
    if !every.is_empty() && chosen.len() > every.len() / 2 {
        return Ok(Tests::All);
    }
    Ok(Tests::Only(chosen.into_iter().collect()))
}

fn identifiers(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split(|c: char| !is_word(c))
        .filter(|word| !word.is_empty())
        .map(move |word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
}

/// Names declared after one of the keywords: `class Foo`, `record Bar`.
fn declared<'t>(text: &'t str, keywords: &[&str]) -> BTreeSet<&'t str> {
    let words: Vec<(usize, &str)> = identifiers(text).collect();
    words
        .windows(2)
        .filter(|pair| {
            let (at, keyword) = pair[0];
            let (next, name) = pair[1];
            keywords.contains(&keyword)
                && text[at + keyword.len()..next].trim().is_empty()
                && name.starts_with(|c: char| c.is_ascii_uppercase())
        })
        .map(|pair| pair[1].1)
        .collect()
}

fn csharp_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("dir entry: {e}"))?.path();
        if path.is_dir() {
            if !path.ends_with("bin") && !path.ends_with("obj") {
                csharp_files(&path, out)?;
            }
        } else if path.extension().is_some_and(|e| e == "cs") {
            out.push(path);
        }
    }
    Ok(())
}

fn read_lossy(path: &Path) -> Result<String, String> {
    let raw = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

/// Test classes to run: changed test files plus test files that mention a type declared in a changed
/// source file.
fn affected_dotnet(changed: &[String], root: &Path) -> Result<Tests, String> {
    let sources: Vec<&String> = changed.iter().filter(|p| p.ends_with(".cs")).collect();
    // A project file, resource or deletion can affect any test.
    let dotnet_first = changed
        .iter()
        .filter(|p| !is_rust_area(p) && is_dotnet_area(p))
        .count();
    if sources.len() != dotnet_first {
        return Ok(Tests::All);
    }
    let mut chosen: BTreeSet<String> = BTreeSet::new();
    if changed
        .iter()
        .any(|p| p == "ProjectMaelstrom/ProjectMaelstrom/Program.cs")
    {
        chosen.extend(CLI_TEST_CLASSES.map(String::from));
    }
    let mut types: BTreeSet<String> = BTreeSet::new();
    for path in sources {
        let source = root.join(path);
        if !source.exists() {
            return Ok(Tests::All);
        }
        let text = read_lossy(&source)?;
        if path.starts_with(TESTS_PREFIX) {
            chosen.extend(declared(&text, &["class"]).into_iter().map(String::from));
        } else {
            let kinds = ["class", "record", "struct", "enum", "interface"];
            types.extend(declared(&text, &kinds).into_iter().map(String::from));
        }
    }
    if !types.is_empty() {
        let mut files = Vec::new();
        csharp_files(&root.join(TESTS_PREFIX), &mut files)?;
        for file in files {
            let text = read_lossy(&file)?;
            if identifiers(&text).any(|(_, word)| types.contains(word)) {
                chosen.extend(declared(&text, &["class"]).into_iter().map(String::from));
            }
        }
    }
    if chosen.len() > MAX_TEST_CLASSES {
        return Ok(Tests::All);
    }
    Ok(Tests::Only(chosen.into_iter().collect()))
}

fn affected(check: &str, changed: &[String], root: &Path) -> Result<Option<Tests>, String> {
    match check {
        "rust" => affected_rust(changed, root).map(Some),
        "python" => affected_python(changed, root).map(Some),
        "dotnet" => affected_dotnet(changed, root).map(Some),
        _ => Ok(None),
    }
}

/// Holds one shared build folder; released when dropped. The lock sits beside the folder, so gate
/// runs from any checkout or build of this binary exclude each other.
fn lock(out_dir: &Path, name: &str) -> Result<File, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let path = out_dir.join(format!("{name}.lock"));
    let file = File::options()
        .read(true)
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    let started = Instant::now(); // ALLOWED_AMBIENT: bounds the wait for another gate run.
    let mut announced = false;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::Error(e)) => return Err(format!("lock {}: {e}", path.display())),
            Err(fs::TryLockError::WouldBlock) => {}
        }
        if started.elapsed() > LOCK_WAIT {
            return Err(String::from("another gate run held the lock too long"));
        }
        if !announced {
            println!("gate: waiting for another gate run to finish");
            announced = true;
        }
        std::thread::sleep(LOCK_POLL);
    }
}

/// The outcome of one check.
struct Outcome {
    check: &'static str,
    ok: bool,
    seconds: f64,
    tail: String,
}

/// Distinct error lines (at most [`MAX_FLAGGED`]) followed by the closing lines.
fn tail_of(output: &str) -> String {
    let lines: Vec<&str> = output.trim().lines().collect();
    let mut seen = BTreeSet::new();
    let mut kept: Vec<&str> = lines
        .iter()
        .filter(|line| {
            line.contains(" error ")
                || ["FAIL:", "ERROR:", "error["]
                    .iter()
                    .any(|mark| line.trim_start().starts_with(mark))
        })
        .map(|line| line.trim())
        .filter(|line| seen.insert(*line))
        .take(MAX_FLAGGED)
        .collect();
    kept.extend(&lines[lines.len().saturating_sub(TAIL_LINES)..]);
    kept.join("\n")
}

/// One build step's process. `cargo xtask` runs under a rustup proxy that exports
/// `RUSTUP_TOOLCHAIN`; it is dropped so the checkout's own `rust-toolchain.toml` decides.
fn step_command(program: &str, args: &[String], env: &Environment, cwd: &Path) -> Command {
    let mut command = isolated(program, cwd);
    command
        .args(args)
        .env_remove("RUSTUP_TOOLCHAIN")
        .envs(env.iter().map(|(key, value)| (key, value)));
    command
}

/// Runs the steps in order and stops at the first failure.
fn run_steps(steps: &[Step], env: &Environment, cwd: &Path) -> (bool, String) {
    let mut tail = String::new();
    for step in steps {
        match step {
            Step::Run(words) => {
                let Some((program, args)) = words.split_first() else {
                    return (false, String::from("empty command"));
                };
                let done = match step_command(program, args, env, cwd).output() {
                    Ok(done) => done,
                    Err(e) => return (false, format!("cannot run {program}: {e}")),
                };
                let mut output = String::from_utf8_lossy(&done.stdout).into_owned();
                output.push_str(&String::from_utf8_lossy(&done.stderr));
                tail = tail_of(&output);
                if !done.status.success() {
                    return (false, tail);
                }
            }
            Step::Copy { from, to } => {
                let target = cwd.join(to);
                let copied = target
                    .parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| fs::copy(from, &target));
                if let Err(e) = copied {
                    return (false, format!("copy {}: {e}", from.display()));
                }
            }
        }
    }
    (true, tail)
}

/// The checks run in this process against `root`.
fn inspect(check: &str, root: &Path) -> Result<Vec<String>, String> {
    match check {
        "abi" => crate::verify_ffi_abi(root).map(|_| Vec::new()),
        "board" => {
            let board = root.join(board_checks::DEFAULT_BOARD);
            let report = board_checks::check_board(root, &board, true)?;
            Ok([report.errors, report.warnings].concat())
        }
        "claims" => {
            let report = claim_checks::check_claims(root)?;
            let mut found = report.warnings;
            found.extend(report.fresh.iter().map(|v| format!("REGISTRY: {v}")));
            found.extend(report.stale.iter().map(|v| format!("BASELINE STALE: {v}")));
            Ok(found)
        }
        "response" => text_checks::check_responses(root).map(|(_, warnings)| warnings),
        "packs" => pack_reference_checks::verify(root).map(|_| Vec::new()),
        "encoding" => {
            let names = text_checks::tracked_files(root)?;
            let report = text_checks::scan_encoding(root, &names);
            Ok(report
                .violations
                .iter()
                .map(|(name, reason)| format!("{name}: {reason}"))
                .collect())
        }
        other => Err(format!("unknown check {other}")),
    }
}

fn run_check(
    check: &'static str,
    tests: &Tests,
    cwd: &Path,
    out_dir: &Path,
    fresh: bool,
) -> Result<Outcome, String> {
    let _held = SHARED_BUILD_CHECKS
        .contains(&check)
        .then(|| lock(out_dir, check))
        .transpose()?;
    let started = Instant::now(); // ALLOWED_AMBIENT: reports how long the check took.
    let (ok, tail) = match commands(check, tests, out_dir, fresh) {
        Some((steps, env)) => run_steps(&steps, &env, cwd),
        None => match inspect(check, cwd) {
            Ok(found) => (found.is_empty(), found.join("\n")),
            Err(why) => (false, why),
        },
    };
    Ok(Outcome {
        check,
        ok,
        seconds: started.elapsed().as_secs_f64(),
        tail,
    })
}

fn git_text(command: &mut Command, args: &[&str]) -> Result<String, String> {
    let done = command
        .args(args)
        .output()
        .map_err(|e| format!("run git: {e}"))?;
    if !done.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&done.stdout).trim().to_string())
}

/// Git on the repository, ignoring any `GIT_*` variables.
fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    git_text(&mut isolated("git", repo), args)
}

/// Git with this process's environment, so a hook's own index is the one read.
fn hook_git(repo: &Path, args: &[&str]) -> Result<String, String> {
    git_text(Command::new("git").current_dir(repo), args)
}

/// What is about to be committed.
struct Snapshot {
    commit: String,
    tree: String,
    changed: Vec<String>,
}

/// A dangling commit built from the index, with HEAD as its parent.
fn staged_snapshot(repo: &Path) -> Result<Snapshot, String> {
    let tree = hook_git(repo, &["write-tree"])?;
    let parent = hook_git(repo, &["rev-parse", "HEAD"])?;
    let commit = hook_git(
        repo,
        &[
            "commit-tree",
            &tree,
            "-p",
            &parent,
            "-m",
            "local gate snapshot",
        ],
    )?;
    let changed = hook_git(repo, &["diff", "--cached", "--name-only", "-z"])?
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(String::from)
        .collect();
    Ok(Snapshot {
        commit,
        tree,
        changed,
    })
}

/// A detached throwaway worktree outside the repository, removed when dropped.
struct Checkout<'a> {
    repo: &'a Path,
    holder: PathBuf,
    path: PathBuf,
}

impl<'a> Checkout<'a> {
    fn new(repo: &'a Path, scratch: &Path, commit: &str) -> Result<Self, String> {
        // ALLOWED_AMBIENT: only makes the folder name unique.
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let holder = scratch.join(format!("maelstrom-gate-{}-{stamp}", std::process::id()));
        fs::create_dir(&holder).map_err(|e| format!("create {}: {e}", holder.display()))?;
        let path = holder.join("head");
        let checkout = Self { repo, holder, path };
        let target = checkout.path.to_string_lossy().into_owned();
        git(repo, &["worktree", "add", "--detach", &target, commit])
            .map_err(|why| format!("could not create a checkout: {why}"))?;
        Ok(checkout)
    }
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        let target = self.path.to_string_lossy().into_owned();
        if let Err(why) = git(self.repo, &["worktree", "remove", "--force", &target]) {
            eprintln!("gate: checkout not removed cleanly: {why}");
        }
        if let Err(e) = fs::remove_dir_all(&self.holder) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("gate: left {}: {e}", self.holder.display());
            }
        }
    }
}

fn marker_path(repo: &Path) -> Result<PathBuf, String> {
    Ok(repo.join(git(repo, &["rev-parse", "--git-path", "local-gate-pass"])?))
}

/// The commit-msg hook step: adds a `Local-Gate` trailer when the tree being committed is the tree
/// that passed. A missing or unreadable marker leaves the commit unstamped for `--audit` to list.
fn stamp(repo: &Path, message: &str) -> Result<(), String> {
    let marker = marker_path(repo)?;
    let Some(record) = fs::read_to_string(&marker)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    else {
        return Ok(());
    };
    let tree = hook_git(repo, &["write-tree"])?;
    if record["tree"] != tree.as_str() {
        return Ok(());
    }
    let checks: Vec<&str> = record["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mode = record["mode"].as_str().unwrap_or("quick");
    let short = tree.get(..12).unwrap_or(&tree);
    let trailer = format!(
        "Local-Gate: passed ({}; {mode}; tree {short})",
        checks.join(", ")
    );
    git(
        repo,
        &[
            "interpret-trailers",
            "--in-place",
            "--if-exists",
            "replace",
            "--trailer",
            &trailer,
            message,
        ],
    )?;
    fs::remove_file(&marker).map_err(|e| format!("remove {}: {e}", marker.display()))
}

/// `(commit, author, subject)` of the log lines that carry no `Local-Gate` trailer.
fn unstamped(log: &str, include_exempt: bool) -> Vec<(String, String, String)> {
    log.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let (commit, author) = (parts.next()?, parts.next()?);
            let (trailer, subject) = (parts.next()?, parts.next()?);
            let exempt = !include_exempt && HISTORICAL_UNSTAMPED_EXEMPTIONS.contains(&commit);
            (trailer.trim().is_empty() && !exempt).then(|| {
                let short = commit.get(..8).unwrap_or(commit);
                (short.to_string(), author.to_string(), subject.to_string())
            })
        })
        .collect()
}

/// Lists commits without a stamp; returns true when there are none. With no range named, covers
/// the commits since the stamping hook was added, ignoring merged history older than it.
fn audit(repo: &Path, revisions: Option<&str>, include_exempt: bool) -> Result<bool, String> {
    let mut since = None;
    let revisions = match revisions {
        Some(range) => range.to_string(),
        None => {
            // A shallow clone makes its oldest commit look like the one that added the hook, which
            // leaves an empty range that would pass.
            if git(repo, &["rev-parse", "--is-shallow-repository"])? != "false" {
                return Err(String::from(
                    "the audit needs full history; this clone is shallow (CI: fetch-depth: 0)",
                ));
            }
            let added = git(
                repo,
                &[
                    "log",
                    "--diff-filter=A",
                    "--format=%H",
                    "--",
                    ".githooks/commit-msg",
                ],
            )?;
            match added.lines().last() {
                Some(first) => {
                    let date = git(repo, &["show", "-s", "--format=%cI", first])?;
                    since = Some(format!("--since={date}"));
                    format!("{first}..HEAD")
                }
                None => String::from("HEAD~1..HEAD"),
            }
        }
    };
    let mut args = vec!["log", "--no-merges"];
    args.extend(since.as_deref());
    args.push("--format=%H%x09%an%x09%(trailers:key=Local-Gate,valueonly,separator=;)%x09%s");
    args.push(&revisions);
    let missing = unstamped(&git(repo, &args)?, include_exempt);
    for (commit, author, subject) in &missing {
        println!("UNGATED  {commit}  {author}  {subject}");
    }
    println!(
        "audit: {} commit(s) in {revisions} without a Local-Gate stamp",
        missing.len()
    );
    Ok(missing.is_empty())
}

/// The gate's command line.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    head: bool,
    staged: bool,
    auto: bool,
    affected: bool,
    full: bool,
    strict_historical: bool,
    install_hooks: bool,
    stamp: Option<String>,
    /// `Some(None)` audits the default range.
    audit: Option<Option<String>>,
    only: Vec<&'static str>,
    out: Option<PathBuf>,
    report: Option<PathBuf>,
    /// The repository to check, for a gate binary built somewhere else.
    repo: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        only: CHECKS.to_vec(),
        ..Options::default()
    };
    let mut rest = args.iter().peekable();
    while let Some(arg) = rest.next() {
        let mut value = || {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--head" => options.head = true,
            "--staged" => options.staged = true,
            "--auto" => options.auto = true,
            "--affected" => options.affected = true,
            "--full" => options.full = true,
            "--strict-historical" => options.strict_historical = true,
            "--install-hooks" => options.install_hooks = true,
            "--stamp" => options.stamp = Some(value()?),
            "--out" => options.out = Some(PathBuf::from(value()?)),
            "--report" => options.report = Some(PathBuf::from(value()?)),
            "--repo" => options.repo = Some(PathBuf::from(value()?)),
            "--only" => {
                let named = value()?;
                let mut wanted = BTreeSet::new();
                for name in named.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    let known = CHECKS.iter().find(|check| **check == name);
                    wanted.insert(*known.ok_or_else(|| format!("unknown check: {name}"))?);
                }
                if wanted.is_empty() {
                    return Err(String::from("--only names no check"));
                }
                options.only.retain(|check| wanted.contains(check));
            }
            "--audit" => {
                let range = rest.next_if(|next| !next.starts_with("--")).cloned();
                options.audit = Some(range);
            }
            other => return Err(format!("unknown gate argument '{other}'")),
        }
    }
    if (options.auto || options.affected) && !options.staged {
        return Err(String::from("--auto and --affected need --staged"));
    }
    if options.head && options.staged {
        return Err(String::from("use --head or --staged, not both"));
    }
    Ok(options)
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    fs::write(path, format!("{value:#}")).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Runs `cargo xtask gate`; `Ok(false)` means a check failed. `scratch` is the system temporary
/// folder, which holds the shared build output and the throwaway checkouts.
pub fn run(repo: &Path, scratch: &Path, args: &[String]) -> Result<bool, String> {
    let options = parse(args)?;
    let repo = options.repo.as_deref().unwrap_or(repo);
    if let Some(message) = &options.stamp {
        stamp(repo, message)?;
        return Ok(true);
    }
    if options.install_hooks {
        git(repo, &["config", "core.hooksPath", ".githooks"])?;
        println!("hooks on: core.hooksPath = .githooks (pre-commit gate, commit-msg stamp)");
        return Ok(true);
    }
    if let Some(range) = &options.audit {
        return audit(repo, range.as_deref(), options.strict_historical);
    }
    let snapshot = options.staged.then(|| staged_snapshot(repo)).transpose()?;
    let mut selected = options.only.clone();
    if let Some(snapshot) = &snapshot {
        if options.auto {
            let wanted = area_checks(&snapshot.changed);
            selected.retain(|check| wanted.contains(check));
        }
        println!(
            "gate: staged snapshot of {} file(s); checks: {}",
            snapshot.changed.len(),
            selected.join(", ")
        );
    }
    let out_dir = options
        .out
        .clone()
        .unwrap_or_else(|| scratch.join("maelstrom-gate-out"));
    fs::create_dir_all(&out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let reference = snapshot.as_ref().map_or("HEAD", |s| s.commit.as_str());
    let checkout = (options.head || options.staged)
        .then(|| Checkout::new(repo, scratch, reference))
        .transpose()?;
    let cwd = checkout.as_ref().map_or(repo, |c| c.path.as_path());
    let mut results = Vec::new();
    for check in &selected {
        let mut tests = if options.full {
            Tests::All
        } else {
            Tests::Default
        };
        if let Some(snapshot) = snapshot
            .as_ref()
            .filter(|_| options.affected && !options.full)
        {
            if let Some(narrowed) = affected(check, &snapshot.changed, cwd)? {
                let shown = match &narrowed {
                    Tests::Only(names) if names.is_empty() => String::from("none (build only)"),
                    Tests::Only(names) => names.join(", "),
                    _ => String::from("all"),
                };
                println!("gate: {check} tests: {shown}");
                tests = narrowed;
            }
        }
        results.push(run_check(check, &tests, cwd, &out_dir, checkout.is_some())?);
    }
    drop(checkout);
    for result in &results {
        let verdict = if result.ok { "PASS" } else { "FAIL" };
        println!("{verdict}  {:<8} {:>6.1}s", result.check, result.seconds);
        if !result.ok {
            println!("      {}", result.tail.replace('\n', "\n      "));
        }
    }
    let passed = !results.is_empty() && results.iter().all(|result| result.ok);
    if let Some(path) = &options.report {
        let rows: Vec<Value> = results
            .iter()
            .map(|r| json!({"check": r.check, "ok": r.ok, "seconds": r.seconds, "tail": r.tail}))
            .collect();
        write_json(
            path,
            &json!({"head": options.head, "staged": options.staged, "full": options.full,
                "passed": passed, "results": rows}),
        )?;
    }
    if let Some(snapshot) = snapshot.as_ref().filter(|_| passed) {
        let mode = match (options.full, options.affected) {
            (true, _) => "full",
            (false, true) => "affected",
            (false, false) => "quick",
        };
        write_json(
            &marker_path(repo)?,
            &json!({"tree": snapshot.tree, "checks": selected, "mode": mode}),
        )?;
    }
    println!("gate: {}", if passed { "passed" } else { "FAILED" });
    Ok(passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!("gate-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("mkdir fixture");
            Self(root)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, text).expect("write fixture");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| p.to_string()).collect()
    }

    fn only(list: &[&str]) -> Tests {
        Tests::Only(paths(list))
    }

    #[test]
    fn changed_paths_select_their_checks() {
        for (changed, expected) in [
            (&["README.md"][..], &["encoding"][..]),
            (&["crates/maelstrom-core/src/a.rs"], &["rust", "encoding"]),
            (
                &["crates/maelstrom-ffi/src/lib.rs"],
                &["rust", "dotnet", "abi", "encoding"],
            ),
            (&[BRIDGE_SOURCE], &["dotnet", "abi", "packs", "encoding"]),
            (
                &["games/w101/manifest.json"],
                &["dotnet", "packs", "encoding"],
            ),
            (
                &[pack_reference_checks::REGISTER],
                &["rust", "packs", "encoding"],
            ),
            (&["tools/x.py"], &["python", "encoding"]),
            (
                &["docs/coordination/results/R.md"],
                &["board", "claims", "response", "encoding"],
            ),
        ] {
            assert_eq!(area_checks(&paths(changed)), expected, "{changed:?}");
        }
    }

    #[test]
    fn rust_tests_follow_dependants() {
        let fixture = Fixture::new("rust");
        let manifest = |name: &str, extra: &str| format!("[package]\nname = \"{name}\"\n{extra}");
        fixture.write("crates/core/Cargo.toml", &manifest("m-core", ""));
        fixture.write(
            "crates/app/Cargo.toml",
            &manifest("m-app", "[dependencies]\nm-core = { path = \"../core\" }\n"),
        );
        fixture.write(
            "crates/win/Cargo.toml",
            &manifest(
                "m-win",
                "[target.'cfg(windows)'.dependencies]\nm-app = { path = \"../app\" }\n",
            ),
        );
        fixture.write("crates/alone/Cargo.toml", &manifest("m-alone", ""));
        let run = |changed: &[&str]| affected_rust(&paths(changed), &fixture.0).expect("affected");
        assert_eq!(run(&["crates/app/src/lib.rs"]), only(&["m-app", "m-win"]));
        assert_eq!(
            run(&["crates/core/src/lib.rs"]),
            only(&["m-app", "m-core", "m-win"])
        );
        assert_eq!(run(&["crates/alone/x.rs", "crates/core/x.rs"]), Tests::All);
        assert_eq!(run(&["crates/gone/src/lib.rs"]), Tests::All);
        assert_eq!(run(&["Cargo.lock"]), Tests::All);
        assert_eq!(run(&["tools/x.rs"]), Tests::All);
        assert_eq!(run(&["native-policy.toml"]), only(&[]));
    }

    #[test]
    fn python_tests_follow_imports() {
        let fixture = Fixture::new("python");
        fixture.write("tools/tests/test_a.py", "from alpha import x\n");
        fixture.write("tools/tests/test_b.py", "run('tools/beta.py')\n");
        fixture.write("tools/tests/test_c.py", "import alphabet\n# beta.pyc\n");
        fixture.write("tools/tests/test_d.py", "pass\n");
        let run =
            |changed: &[&str]| affected_python(&paths(changed), &fixture.0).expect("affected");
        assert_eq!(run(&["tools/alpha.py"]), only(&["test_a.py"]));
        assert_eq!(run(&["tools/beta.py"]), only(&["test_b.py"]));
        assert_eq!(run(&["tools/tests/test_gone.py"]), only(&[]));
        assert_eq!(
            run(&["tools/alpha.py", "tools/beta.py", "tools/tests/test_d.py"]),
            Tests::All
        );
        assert_eq!(run(&["tools/tests/helper.py"]), Tests::All);
        assert_eq!(run(&["tools/fixtures/a.json"]), Tests::All);
    }

    #[test]
    fn csharp_tests_follow_declared_types() {
        let fixture = Fixture::new("dotnet");
        let source = "ProjectMaelstrom/ProjectMaelstrom/Widget.cs";
        fixture.write(
            source,
            "public sealed record  Widget(int Id);\n// class of its own\n",
        );
        fixture.write(
            &format!("{TESTS_PREFIX}WidgetTests.cs"),
            "class WidgetTests { Widget w; }",
        );
        fixture.write(
            &format!("{TESTS_PREFIX}OtherTests.cs"),
            "class OtherTests { Widgets w; }",
        );
        fixture.write(
            &format!("{TESTS_PREFIX}obj/Generated.cs"),
            "class Generated { Widget w; }",
        );
        let run =
            |changed: &[&str]| affected_dotnet(&paths(changed), &fixture.0).expect("affected");
        assert_eq!(run(&[source]), only(&["WidgetTests"]));
        assert_eq!(
            run(&["ProjectMaelstrom/ProjectMaelstrom/Gone.cs"]),
            Tests::All
        );
        assert_eq!(run(&[source, "ProjectMaelstrom/x.csproj"]), Tests::All);
        assert_eq!(run(&["MaelstromNavigation/x.cs"]), Tests::All);
    }

    #[test]
    fn narrowing_decides_whether_tests_run() {
        let out = Path::new("out");
        let words = |check: &str, tests: &Tests| {
            let (steps, _) = commands(check, tests, out, false).expect("build check");
            steps
                .iter()
                .map(|step| match step {
                    Step::Run(words) => words.join(" "),
                    Step::Copy { to, .. } => format!("copy {to}"),
                })
                .collect::<Vec<_>>()
        };
        let build = words("rust", &only(&[]));
        assert_eq!(build, words("rust", &Tests::Default));
        assert!(build[0].ends_with("-- verify-glassbox"));
        assert_eq!(build[1], "cargo check --workspace --offline --all-targets");
        assert_eq!(
            words("rust", &only(&["a", "b"]))[1],
            "cargo test --offline --no-fail-fast -p a -p b"
        );
        assert_eq!(words("rust", &Tests::All).len(), 3);
        assert!(words("dotnet", &Tests::Default)[0].starts_with("dotnet build"));
        let some = words("dotnet", &only(&["A"]));
        assert_eq!(some[1], "copy target/release/maelstrom_ffi.dll");
        assert!(some[2].ends_with("--filter FullyQualifiedName~.A."));
        assert_eq!(words("python", &only(&[])).len(), 1);
        assert!(words("python", &Tests::Default)[1].ends_with("-p test_*.py"));
        assert_eq!(words("python", &Tests::All).len(), 3);
        assert!(commands("board", &Tests::All, out, false).is_none());
    }

    #[test]
    fn failures_stop_the_steps_and_keep_the_error_lines() {
        let output = format!(
            "error[E1]: first\n{}error[E1]: first\n",
            "noise\n".repeat(20)
        );
        let tail = tail_of(&output);
        assert_eq!(tail.matches("error[E1]").count(), 2);
        assert_eq!(tail.lines().count(), 1 + TAIL_LINES);
        let here = std::env::temp_dir();
        let missing = [run_step(&["no-such-tool-for-the-gate"])];
        assert!(!run_steps(&missing, &Vec::new(), &here).0);
        let failing = [
            run_step(&["git", "no-such-subcommand"]),
            run_step(&["git", "version"]),
        ];
        let (ok, tail) = run_steps(&failing, &Vec::new(), &here);
        assert!(!ok && tail.contains("no-such-subcommand"), "{tail}");
        let copy = [Step::Copy {
            from: here.join("no-such-library"),
            to: "x",
        }];
        assert!(!run_steps(&copy, &Vec::new(), &here).0);
    }

    #[test]
    fn build_steps_take_the_toolchain_from_the_checkout() {
        let command = step_command("cargo", &[], &Vec::new(), Path::new("."));
        let dropped = |(name, value): (&std::ffi::OsStr, Option<&std::ffi::OsStr>)| {
            name == "RUSTUP_TOOLCHAIN" && value.is_none()
        };
        assert!(command.get_envs().any(dropped));
    }

    #[test]
    fn a_held_build_folder_is_exclusive() {
        let fixture = Fixture::new("lock");
        let held = lock(&fixture.0, "rust").expect("lock");
        let second = File::open(fixture.0.join("rust.lock")).expect("open");
        assert!(second.try_lock().is_err());
        drop(held);
        assert!(second.try_lock().is_ok());
    }

    #[test]
    fn arguments_are_checked() {
        let parsed = |line: &str| parse(&paths(&line.split(' ').collect::<Vec<_>>()));
        let options = parsed("--staged --auto --only encoding,rust --audit --full").expect("parse");
        assert_eq!(options.only, ["rust", "encoding"]);
        assert_eq!(options.audit, Some(None));
        assert!(options.full);
        assert_eq!(
            parsed("--audit a..b").expect("parse").audit,
            Some(Some(String::from("a..b")))
        );
        for bad in [
            "--auto",
            "--affected",
            "--head --staged",
            "--only nope",
            "--only ,",
            "--x",
        ] {
            assert!(parsed(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn audit_lists_unstamped_commits() {
        let exempt = HISTORICAL_UNSTAMPED_EXEMPTIONS[0];
        let log = format!(
            "aaaaaaaaaaaa\tA\tpassed (encoding)\tstamped\nbbbbbbbbbbbb\tB\t\tbare\twith tab\n{exempt}\tC\t\told"
        );
        assert_eq!(
            unstamped(&log, false),
            [("bbbbbbbb".into(), "B".into(), "bare\twith tab".into())]
        );
        assert_eq!(unstamped(&log, true).len(), 2);
    }

    #[test]
    fn the_hooks_build_from_head_and_run_affected_tests_by_default() {
        let hooks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks");
        let read = |name: &str| fs::read_to_string(hooks.join(name)).expect(name);
        let before = read("pre-commit");
        assert!(before.contains("mode=\"--affected\""));
        assert!(before.contains("gate --repo \"$root\" --staged --auto $mode"));
        assert!(read("commit-msg").contains("gate --repo \"$root\" --stamp \"$1\""));
        let build = read("build-gate");
        assert!(build.contains("git -C \"$root\" archive HEAD"));
        assert!(build.contains("-p xtask --no-default-features"));
        assert_eq!(
            area_checks(&paths(&[".githooks/pre-commit"])),
            ["rust", "encoding"]
        );
    }

    #[test]
    fn a_named_repository_is_checked_and_a_shallow_audit_is_refused() {
        let fixture = Fixture::new("shallow");
        let repo = fixture.0.join("repo");
        fixture.write("repo/.githooks/commit-msg", "hook\n");
        let run_git = |at: &Path, args: &[&str]| git(at, args).expect("git");
        run_git(&repo, &["init", "-q"]);
        run_git(&repo, &["config", "user.name", "f"]);
        run_git(&repo, &["config", "user.email", "f@localhost"]);
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-qm", "adds the hook"]);
        fixture.write("repo/a.md", "text\n");
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-qm", "unstamped"]);
        let named = |at: &Path| {
            let args = paths(&["--repo", &at.to_string_lossy(), "--audit"]);
            run(Path::new("not-a-repository"), &fixture.0, &args)
        };
        assert_eq!(named(&repo), Ok(false));

        let source = format!("file:///{}", repo.to_string_lossy().replace('\\', "/"));
        run_git(
            &fixture.0,
            &["clone", "-q", "--depth", "1", &source, "shallow"],
        );
        let refused = named(&fixture.0.join("shallow")).expect_err("shallow");
        assert!(refused.contains("shallow"), "{refused}");
    }

    #[test]
    fn a_staged_change_is_checked_in_its_own_checkout_and_stamped() {
        let fixture = Fixture::new("repo");
        let repo = fixture.0.join("repo");
        let scratch = fixture.0.join("scratch");
        fs::create_dir_all(&scratch).expect("mkdir");
        fixture.write("repo/a.md", "fine\n");
        let run_git = |args: &[&str]| git(&repo, args).expect("git");
        run_git(&["init", "-q"]);
        run_git(&["config", "user.name", "f"]);
        run_git(&["config", "user.email", "f@localhost"]);
        run_git(&["add", "."]);
        run_git(&["commit", "-qm", "first"]);
        let gate = || run(&repo, &scratch, &paths(&["--staged", "--auto"]));
        // A broken file that is staged fails, even when the working copy has since been repaired.
        fs::write(repo.join("a.md"), b"raw \x96 byte\n").expect("write");
        run_git(&["add", "a.md"]);
        fixture.write("repo/a.md", "fine again\n");
        assert_eq!(gate(), Ok(false));
        assert!(!marker_path(&repo).expect("marker").exists());
        run_git(&["add", "a.md"]);
        assert_eq!(gate(), Ok(true));
        fixture.write("message.txt", "second\n");
        let message = fixture.0.join("message.txt");
        stamp(&repo, &message.to_string_lossy()).expect("stamp");
        let stamped = fs::read_to_string(&message).expect("read");
        assert!(
            stamped.contains("Local-Gate: passed (encoding; quick; tree "),
            "{stamped}"
        );
        assert!(!marker_path(&repo).expect("marker").exists());
        // Nothing is left behind.
        assert_eq!(run_git(&["worktree", "list"]).lines().count(), 1);
        assert_eq!(fs::read_dir(&scratch).expect("scratch").count(), 1);
    }
}
