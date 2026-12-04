//! Claim-evidence gate: the Rust counterpart of `tools/check_claim_evidence.py`. It only reads.
//!
//! Report warnings (fatal only with `--strict`): a result report cites a path or `test_*` name the
//! checkout does not have, states a test count that disagrees with the test file, or uses an
//! absolute claim. Registry violations (always fatal unless listed in the baseline): a released
//! claim without an evidenced `release_note`, or owning a missing or uncommitted path. A file
//! listed in the [`crate::retired`] record is not a missing path.
//!
//! Unlike the Python checker, a git command that fails is an error. Python walked the directory
//! instead of reading the file list, and silently skipped the uncommitted-path check.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::retired::retired_paths;
use crate::text_checks::{isolated, tracked_files};

const RESULTS: &str = "docs/coordination/results";
const CLAIMS: &str = "docs/coordination/claims.json";
const BASELINE: &str = "tools/claim_evidence_baseline.txt";
/// A report carrying one of these has acknowledged its defects and is skipped (any case).
const ACKNOWLEDGED: [&str; 4] = [
    "audit corrections",
    "audit note",
    "update note",
    "integration review correction",
];
/// Gap audits list proposed tests that do not exist yet.
const GAP_AUDIT: &str = "architectural gap audit";
/// Top-level directories whose backticked file paths must exist.
const PATH_ROOTS: [&str; 8] = [
    "crates",
    "tools",
    "docs",
    "ProjectMaelstrom",
    "scripts",
    "integrations",
    "MaelstromToolkit",
    "TestData",
];
/// Vendored sources are checked like first-party paths.
const VENDORED_ROOT: &str = "third_party";
/// Git-ignored build output; never expected to be committed.
const BUILD_OUTPUT: [&str; 3] = ["/bin/", "/obj/", "/target/"];
const BANNED: [&str; 4] = [
    "100% reliable",
    "immutably proven",
    "proven fact",
    "guaranteed optimal",
];
/// Marks the one registry violation that only describes the working tree, not the records.
const UNCOMMITTED: &str = ": owned path not committed: ";

/// What one run of the gate found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ClaimReport {
    /// `report.md: warning`, fatal only in strict mode.
    pub warnings: Vec<String>,
    /// Every registry violation, grandfathered or not, each prefixed with its task id.
    pub violations: Vec<String>,
    /// Violations whose task is not in the baseline.
    pub fresh: Vec<String>,
    /// Baseline entries that no longer violate; the baseline may only shrink.
    pub stale: Vec<String>,
    /// True when there is no `claims.json` under this root, so the registry was not checked.
    pub registry_skipped: bool,
}

impl ClaimReport {
    /// Takes the uncommitted-path violations out of the failing set and returns them. In a shared
    /// working tree they are work in flight; the local gate and CI see a committed snapshot.
    pub fn set_aside_uncommitted(&mut self) -> Vec<String> {
        let (aside, fresh) = std::mem::take(&mut self.fresh)
            .into_iter()
            .partition(|violation| violation.contains(UNCOMMITTED));
        self.fresh = fresh;
        aside
    }

    /// True when the gate must fail.
    pub fn fails(&self, strict: bool) -> bool {
        !self.fresh.is_empty() || !self.stale.is_empty() || (strict && !self.warnings.is_empty())
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Non-empty backticked spans, paired left to right.
fn backticked(text: &str) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let after = &rest[open + 1..];
        match after.find('`') {
            None => break,
            // An empty pair: the second backtick may open the next span.
            Some(0) => rest = after,
            Some(close) => {
                found.insert(&after[..close]);
                rest = &after[close + 1..];
            }
        }
    }
    found
}

fn is_cited_path(token: &str) -> bool {
    let Some((root, rest)) = token.split_once('/') else {
        return false;
    };
    (PATH_ROOTS.contains(&root) || root == VENDORED_ROOT)
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./-".contains(c))
        && rest.rsplit_once('.').is_some_and(|(stem, extension)| {
            !stem.is_empty()
                && !extension.is_empty()
                && extension.chars().all(|c| c.is_ascii_alphanumeric())
        })
        && !token.contains("...")
}

fn is_test_name(token: &str) -> bool {
    token.strip_prefix("test_").is_some_and(|rest| {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn word_run(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    &text[..end]
}

/// Names defined by `fn test_*` or `def test_*` in tracked sources, plus `test_*` file stems.
fn known_test_names(root: &Path, files: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for name in files {
        if name.ends_with(".rs") || name.ends_with(".py") {
            match fs::read(root.join(name)) {
                Ok(raw) => {
                    let text = String::from_utf8_lossy(&raw);
                    for keyword in ["fn ", "def "] {
                        for (at, _) in text.match_indices(keyword) {
                            let candidate = word_run(&text[at + keyword.len()..]);
                            if is_test_name(candidate) {
                                names.insert(candidate.to_string());
                            }
                        }
                    }
                }
                // Deleted but still tracked: it defines nothing.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("read {name}: {e}")),
            }
        }
        let base = name.rsplit('/').next().unwrap_or(name);
        let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
        if stem.starts_with("test_") {
            names.insert(stem.to_string());
        }
    }
    Ok(names)
}

/// `(test target, claimed count)` from a line such as ``cargo test --test name`: 3 passed`.
fn count_claim(line: &str) -> Option<(&str, u64)> {
    let (name, tail) = line.match_indices("--test ").find_map(|(at, flag)| {
        let rest = &line[at + flag.len()..];
        let name = word_run(rest);
        (!name.is_empty()).then(|| (name, &rest[name.len()..]))
    })?;
    tail.match_indices(" passed").find_map(|(at, _)| {
        let head = &tail[..at];
        let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let count = head[head.len() - digits..].parse().ok()?;
        Some((name, count))
    })
}

fn rust_test_count(root: &Path, files: &BTreeSet<String>, target: &str) -> Option<u64> {
    let suffix = format!("/tests/{target}.rs");
    let file = files
        .iter()
        .find(|name| name.starts_with("crates/") && name.ends_with(&suffix))?;
    let raw = fs::read(root.join(file)).ok()?;
    Some(String::from_utf8_lossy(&raw).matches("#[test]").count() as u64)
}

/// Warnings for one report body; empty when acknowledged or clean.
fn check_report(
    text: &str,
    root: &Path,
    files: &BTreeSet<String>,
    tests: &BTreeSet<String>,
    retired: &BTreeSet<String>,
) -> Vec<String> {
    let lower = text.to_lowercase();
    if ACKNOWLEDGED.iter().any(|phrase| lower.contains(phrase)) || text.contains(GAP_AUDIT) {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for token in backticked(text) {
        if BUILD_OUTPUT.iter().any(|part| token.contains(part)) {
            continue;
        }
        if is_cited_path(token) {
            if !files.contains(token) && !root.join(token).exists() && !retired.contains(token) {
                warnings.push(format!("cited path does not exist: {token}"));
            }
        } else if is_test_name(token) && !tests.contains(token) {
            warnings.push(format!("cited test does not exist: {token}"));
        }
    }
    for (target, claimed) in text.lines().filter_map(count_claim) {
        if let Some(actual) = rust_test_count(root, files, target) {
            if actual != claimed {
                warnings.push(format!(
                    "claims {claimed} passed for --test {target} but the file has {actual} #[test] items"
                ));
            }
        }
    }
    for phrase in BANNED {
        // A phrase right after a quotation mark is being quoted, usually to refute it.
        if lower
            .match_indices(phrase)
            .any(|(at, _)| !lower[..at].ends_with(['"', '\'']))
        {
            warnings.push(format!("absolute claim: {phrase}"));
        }
    }
    warnings
}

/// A release note must name something checkable: a commit hash, an exit code, a command or a log.
fn has_evidence_marker(note: &str) -> bool {
    let lower = note.to_lowercase();
    let hash = lower
        .split(|c: char| !is_word(c))
        .any(|word| (7..=40).contains(&word.len()) && word.chars().all(|c| c.is_ascii_hexdigit()));
    hash || ["exit code", "```", "command"]
        .iter()
        .any(|marker| lower.contains(marker))
        || ["`python ", "`cargo ", "`dotnet ", "`git "]
            .iter()
            .any(|marker| lower.contains(marker))
        || lower
            .match_indices(".log")
            .any(|(at, found)| !lower[at + found.len()..].starts_with(is_word))
}

/// Paths git reports as modified or untracked.
fn dirty_paths(root: &Path) -> Result<BTreeSet<String>, String> {
    let done = isolated("git", root)
        .args(["status", "--porcelain", "-z"])
        .output()
        .map_err(|e| format!("run git status: {e}"))?;
    if !done.status.success() {
        return Err(format!(
            "git status failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    Ok(parse_status(&done.stdout))
}

/// Reads `git status --porcelain -z`: `XY path`, and for a rename or copy the origin follows as its
/// own record, which is not itself dirty.
fn parse_status(raw: &[u8]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut records = raw.split(|&b| b == 0);
    while let Some(record) = records.next() {
        if record.len() <= 3 {
            continue;
        }
        if record[..2].iter().any(|&b| b == b'R' || b == b'C') {
            let _origin = records.next();
        }
        found.insert(String::from_utf8_lossy(&record[3..]).into_owned());
    }
    found
}

fn owned_paths(claim: &Value) -> impl Iterator<Item = &str> {
    claim["owned_paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// One string per defect in a released claim. `dirty` is consulted only when an owned path exists.
fn claim_violations(
    root: &Path,
    claims: &[Value],
    retired: &BTreeSet<String>,
    dirty: &dyn Fn() -> Result<BTreeSet<String>, String>,
) -> Result<Vec<String>, String> {
    if claims.iter().any(|claim| !claim.is_object()) {
        return Err(format!("{CLAIMS}: every claim must be an object"));
    }
    // Claimed work in flight is exempt from the uncommitted-path rule.
    let active: BTreeSet<&str> = claims
        .iter()
        .filter(|claim| claim["state"] == "active")
        .flat_map(owned_paths)
        .collect();
    let mut uncommitted = None;
    let mut found = Vec::new();
    for claim in claims.iter().filter(|claim| claim["state"] == "released") {
        let task = claim["task_id"].as_str().unwrap_or("?");
        let note = claim["release_note"].as_str().unwrap_or("").trim();
        if note.is_empty() {
            found.push(format!("{task}: released without release_note"));
        } else if !has_evidence_marker(note) {
            found.push(format!(
                "{task}: release_note has no evidence marker (commit hash, exit code, command or log path)"
            ));
        }
        for owned in owned_paths(claim).filter(|path| !path.starts_with(".local/")) {
            if !root.join(owned).exists() {
                if !retired.contains(owned) {
                    found.push(format!("{task}: owned path missing: {owned}"));
                }
                continue;
            }
            if active.contains(owned) {
                continue;
            }
            let dirty = match &mut uncommitted {
                Some(known) => known,
                empty => empty.insert(dirty()?),
            };
            let below = format!("{}/", owned.trim_end_matches('/'));
            if dirty
                .iter()
                .any(|path| path == owned || path.starts_with(&below))
            {
                found.push(format!("{task}{UNCOMMITTED}{owned}"));
            }
        }
    }
    Ok(found)
}

fn load_baseline(root: &Path) -> Result<BTreeSet<String>, String> {
    match fs::read(root.join(BASELINE)) {
        Ok(raw) => Ok(String::from_utf8_lossy(&raw)
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(|line| line.trim().to_string())
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(format!("read {BASELINE}: {e}")),
    }
}

/// Runs the gate over `root` with an explicit file list and dirty-path source.
fn check_with(
    root: &Path,
    files: &BTreeSet<String>,
    dirty: &dyn Fn() -> Result<BTreeSet<String>, String>,
) -> Result<ClaimReport, String> {
    let tests = known_test_names(root, files)?;
    let retired = retired_paths(root)?;
    let mut reports = Vec::new();
    match fs::read_dir(root.join(RESULTS)) {
        Ok(entries) => {
            for entry in entries {
                let path = entry.map_err(|e| format!("read {RESULTS}: {e}"))?.path();
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
                {
                    reports.push(path);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("read {RESULTS}: {e}")),
    }
    reports.sort();
    let mut report = ClaimReport::default();
    for path in reports {
        let raw = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        report.warnings.extend(
            check_report(
                &String::from_utf8_lossy(&raw),
                root,
                files,
                &tests,
                &retired,
            )
            .into_iter()
            .map(|warning| format!("{name}: {warning}")),
        );
    }
    if root.join(CLAIMS).is_file() {
        let unreadable = |why: &str| format!("{CLAIMS} exists but is unreadable: {why}");
        let raw = fs::read_to_string(root.join(CLAIMS)).map_err(|e| unreadable(&e.to_string()))?;
        let data: Value = serde_json::from_str(&raw).map_err(|e| unreadable(&e.to_string()))?;
        let claims = data["claims"]
            .as_array()
            .ok_or_else(|| unreadable("no `claims` list"))?;
        report.violations = claim_violations(root, claims, &retired, dirty)?;
    } else {
        report.registry_skipped = true;
    }
    let baseline = load_baseline(root)?;
    let task = |violation: &str| violation.split(':').next().unwrap_or("").to_string();
    let flagged: BTreeSet<String> = report.violations.iter().map(|v| task(v)).collect();
    report.fresh = report
        .violations
        .iter()
        .filter(|v| !baseline.contains(&task(v)))
        .cloned()
        .collect();
    report.stale = baseline.difference(&flagged).cloned().collect();
    Ok(report)
}

/// Runs the gate over the repository at `root`.
pub fn check_claims(root: &Path) -> Result<ClaimReport, String> {
    let files = tracked_files(root)?.into_iter().collect();
    check_with(root, &files, &|| dirty_paths(root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(label: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("claimgate-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("mkdir fixture");
            Self(root)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, text).expect("write fixture");
        }

        fn claims(&self, claims: &str) {
            self.write(CLAIMS, &format!("{{\"claims\": [{claims}]}}"));
        }

        fn run(&self, dirty: &[&str]) -> Result<ClaimReport, String> {
            let files = BTreeSet::from([String::from("crates/demo/tests/demo_tests.rs")]);
            let dirty: BTreeSet<String> = dirty.iter().map(|p| p.to_string()).collect();
            check_with(&self.0, &files, &|| Ok(dirty.clone()))
        }

        fn warnings(&self, text: &str) -> Vec<String> {
            self.write(
                "crates/demo/tests/demo_tests.rs",
                "#[test]\nfn test_alpha() {}\n#[test]\nfn test_beta() {}\n",
            );
            self.write("docs/coordination/results/R.md", text);
            self.run(&[]).expect("run").warnings
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reports_are_checked_against_the_checkout() {
        let fixture = Fixture::new("reports");
        let clean = [
            "See `crates/demo/tests/demo_tests.rs` and `test_alpha`.",
            "`.local/replays/out.json` `other/x.py` `crates/.../x.rs`",
            "`ProjectMaelstrom/App/bin/Release/App.exe`",
            "`cargo test --test demo_tests`: 2 passed",
            "A claim called \"Proven Fact\" is refuted.",
            "`test_missing`\n\n## Audit note (2026-11-19)\nKnown.",
            "architectural gap audit: `test_proposed`",
        ];
        for text in clean {
            assert_eq!(fixture.warnings(text), Vec::<String>::new(), "{text}");
        }
        assert_eq!(
            fixture.warnings("`crates/demo/src/gone.rs` and `test_missing`."),
            [
                "R.md: cited path does not exist: crates/demo/src/gone.rs",
                "R.md: cited test does not exist: test_missing",
            ]
        );
        assert_eq!(backticked("``a`` b `"), BTreeSet::from(["a", " b "]));
        assert_eq!(
            fixture.warnings("`cargo test --test demo_tests`: 15 passed. This is 100% Reliable."),
            [
                "R.md: claims 15 passed for --test demo_tests but the file has 2 #[test] items",
                "R.md: absolute claim: 100% reliable",
            ]
        );
        let report = fixture.run(&[]).expect("run");
        assert!(report.registry_skipped);
        assert!(!report.fails(false));
        assert!(report.fails(true));
    }

    #[test]
    fn released_claims_need_evidence_and_committed_paths() {
        let fixture = Fixture::new("registry");
        let violations = |claims: &str, dirty: &[&str]| {
            fixture.claims(claims);
            fixture.run(dirty).expect("run").violations
        };
        let released = |extra: &str| format!(r#"{{"task_id":"T-1","state":"released"{extra}}}"#);
        assert!(violations(&released(""), &[])[0].contains("without release_note"));
        for weak in [
            "Done, tests passed.",
            "see abc123",
            "catalog.logs",
            "deadbeefzz",
        ] {
            let found = violations(&released(&format!(r#","release_note":"{weak}""#)), &[]);
            assert!(found[0].contains("no evidence marker"), "{weak}");
        }
        for strong in [
            "in 1BABC96.",
            "Exit Code 0",
            "see run.log",
            "ran `cargo test`",
        ] {
            let claim = released(&format!(r#","release_note":"{strong}""#));
            assert_eq!(violations(&claim, &[]), Vec::<String>::new(), "{strong}");
        }
        let note = r#","release_note":"evidence 1babc96""#;
        let gone = released(&format!(
            r#"{note},"owned_paths":["docs/gone.md",".local/x.json"]"#
        ));
        assert_eq!(
            violations(&gone, &[]),
            ["T-1: owned path missing: docs/gone.md"]
        );
        fixture.write("tools/live.py", "x = 1\n");
        for owned in ["tools/live.py", "tools/"] {
            let claim = released(&format!(r#"{note},"owned_paths":["{owned}"]"#));
            assert_eq!(violations(&claim, &["other"]), Vec::<String>::new());
            assert_eq!(
                violations(&claim, &["tools/live.py"]),
                [format!("T-1: owned path not committed: {owned}")]
            );
        }
        let held = released(&format!(r#"{note},"owned_paths":["tools/live.py"]"#));
        let both =
            format!(r#"{held},{{"task_id":"A","state":"active","owned_paths":["tools/live.py"]}}"#);
        assert_eq!(violations(&both, &["tools/live.py"]), Vec::<String>::new());
        fixture.claims(&format!("{held},{}", released("")));
        let mut report = fixture.run(&["tools/live.py"]).expect("run");
        assert_eq!(
            report.set_aside_uncommitted(),
            ["T-1: owned path not committed: tools/live.py"]
        );
        assert_eq!(report.fresh, ["T-1: released without release_note"]);
        assert!(report.fails(false));
    }

    #[test]
    fn only_a_recorded_retirement_excuses_a_missing_file() {
        let fixture = Fixture::new("retired");
        fixture.claims(
            r#"{"task_id":"T-1","state":"released","release_note":"1babc96",
                "owned_paths":["tools/old.py","tools/lost.py"]}"#,
        );
        fixture.write("new.rs", "");
        fixture.write(
            "docs/coordination/results/R.md",
            "`tools/old.py` and `tools/lost.py`.",
        );
        fixture.write(crate::retired::RECORD, "tools/old.py => new.rs\n");
        let report = fixture.run(&[]).expect("run");
        assert_eq!(
            report.warnings,
            ["R.md: cited path does not exist: tools/lost.py"]
        );
        assert_eq!(
            report.violations,
            ["T-1: owned path missing: tools/lost.py"]
        );
        fixture.write("tools/old.py", "");
        assert!(fixture.run(&[]).is_err());
    }

    #[test]
    fn baseline_only_shrinks_and_bad_registry_fails() {
        let fixture = Fixture::new("baseline");
        fixture.claims(r#"{"task_id":"T-1","state":"released"}"#);
        assert!(fixture.run(&[]).expect("run").fails(false));
        fixture.write(BASELINE, "# legacy\nT-1\n");
        let grandfathered = fixture.run(&[]).expect("run");
        assert_eq!(
            (grandfathered.violations.len(), grandfathered.fails(false)),
            (1, false)
        );
        fixture.claims(r#"{"task_id":"T-1","state":"released","release_note":"1babc96"}"#);
        let stale = fixture.run(&[]).expect("run");
        assert_eq!(stale.stale, ["T-1"]);
        assert!(stale.fails(false));
        for broken in ["not json", "{}", r#"{"claims": [1]}"#] {
            fixture.write(CLAIMS, broken);
            assert!(fixture.run(&[]).is_err(), "{broken}");
        }
    }

    #[test]
    fn git_status_records_name_the_dirty_paths() {
        let raw = b" M a.rs\0R  new.rs\0old.rs\0?? dir/\0";
        assert_eq!(
            parse_status(raw),
            BTreeSet::from(["a.rs".into(), "dir/".into(), "new.rs".into()])
        );
        assert!(dirty_paths(Path::new("no-such-directory-here")).is_err());
    }
}
