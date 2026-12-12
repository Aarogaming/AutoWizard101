//! Project-board gate: the Rust counterpart of `tools/check_project_board.py`. It only reads.
//!
//! Errors (always fatal): the board or claim registry is malformed, an evidence path is missing or
//! leaves the repository, a dependency is unknown or cyclic, active claims overlap, or an inventory
//! count disagrees. Claim-record warnings (fatal with `--strict-claims`): a released claim has no
//! `release_note`, or owns a missing or uncommitted file (a file in the [`crate::retired`] record
//! is not missing). Passing says the records are consistent, not that the prose or the reported
//! test results are true.
//!
//! Unlike the Python checker, an unreadable file list is an error (Python skipped the
//! uncommitted-file check), a dangling link cannot be used as a path, and `NaN` is not JSON.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::retired::retired_paths;
use crate::text_checks::tracked_files;

/// The board the gate checks when none is named.
pub const DEFAULT_BOARD: &str = "docs/coordination/workstreams.json";
/// Board and registry files larger than this are refused unread.
const MAX_BYTES: u64 = 1024 * 1024;
const STATUSES: [&str; 6] = [
    "backlog",
    "in_progress",
    "integration_pending",
    "blocked",
    "complete",
    "deferred",
];
const ARCHIVE_SUFFIXES: [&str; 6] = [".zip", ".7z", ".rar", ".tar", ".tgz", ".tar.gz"];
/// A board holds between one and this many workstreams.
const MAX_ROWS: usize = 500;

/// What one run of the gate found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BoardReport {
    pub errors: Vec<String>,
    /// Claim-record warnings; only collected when there are no errors.
    pub warnings: Vec<String>,
    pub workstreams: usize,
}

impl BoardReport {
    /// True when the gate must fail.
    pub fn fails(&self, strict_claims: bool) -> bool {
        !self.errors.is_empty() || (strict_claims && !self.warnings.is_empty())
    }
}

/// The first object key that appears twice in one object of an already valid JSON text.
pub(crate) fn duplicate_key(json: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut objects: Vec<BTreeSet<String>> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'{' => objects.push(BTreeSet::new()),
            b'}' => drop(objects.pop()),
            b'"' => {
                let start = at;
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                // In valid JSON only an object key is followed by a colon.
                let is_key = bytes
                    .get(at + 1..)
                    .is_some_and(|rest| rest.trim_ascii_start().starts_with(b":"));
                if is_key {
                    let key: String = serde_json::from_str(json.get(start..=at)?).ok()?;
                    if !objects.last_mut()?.insert(key.clone()) {
                        return Some(key);
                    }
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// Reads a bounded JSON file, refusing duplicate keys.
pub fn load_json(path: &Path) -> Result<Value, String> {
    let file = fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut raw = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if raw.len() as u64 > MAX_BYTES {
        return Err(String::from("Board exceeds 1 MiB."));
    }
    let text = std::str::from_utf8(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
    let value = serde_json::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
    match duplicate_key(text) {
        Some(key) => Err(format!("Duplicate JSON key: {key}")),
        None => Ok(value),
    }
}

/// Resolves links in the part of `path` that exists and keeps the rest as written.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    match fs::canonicalize(path) {
        Ok(found) => Ok(found),
        // Present but unresolvable, such as a dangling link.
        Err(e) if path.symlink_metadata().is_ok() => Err(e.to_string()),
        Err(e) => match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => Ok(resolve(parent)?.join(name)),
            _ => Err(e.to_string()),
        },
    }
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty())
}

fn count_is(value: &Value, expected: usize) -> bool {
    value.as_u64() == Some(expected as u64)
}

struct Validator<'a> {
    /// Canonical repository root.
    root: &'a Path,
    allow_missing_local: bool,
    /// Deliberately removed files that older evidence may still name.
    retired: BTreeSet<String>,
    errors: Vec<String>,
}

impl Validator<'_> {
    fn fail(&mut self, error: impl Into<String>) {
        self.errors.push(error.into());
    }

    /// The resolved path, or `None` after recording why it is unusable.
    fn path(&mut self, value: &Value, label: &str, existing: bool) -> Option<PathBuf> {
        let Some(value) = text(value) else {
            self.fail(format!("{label}: missing path"));
            return None;
        };
        if value.starts_with('/')
            || value.contains(['\\', ':'])
            || value
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            self.fail(format!(
                "{label}: must be a normalized repository-relative path"
            ));
            return None;
        }
        match resolve(&self.root.join(value)) {
            Err(why) => self.fail(format!("{label}: cannot resolve path: {why}")),
            Ok(found) if !found.starts_with(self.root) => {
                self.fail(format!("{label}: path escapes repository"));
            }
            Ok(found) if existing && !found.is_file() => {
                if self.retired.contains(value) {
                    return None;
                }
                // Git-ignored workspace evidence is absent on clean checkouts.
                if !(self.allow_missing_local && value.starts_with(".local/")) {
                    self.fail(format!("{label}: existing evidence is missing: {value}"));
                }
            }
            Ok(found) => return Some(found),
        }
        None
    }

    fn strings<'v>(&mut self, value: &'v Value, label: &str, nonempty: bool) -> Vec<&'v str> {
        let Some(list) = value.as_array().filter(|l| !(nonempty && l.is_empty())) else {
            let kind = if nonempty { "nonempty " } else { "" };
            self.fail(format!("{label}: expected {kind}list"));
            return Vec::new();
        };
        let Some(found) = list.iter().map(text).collect::<Option<Vec<_>>>() else {
            self.fail(format!("{label}: entries must be nonempty strings"));
            return Vec::new();
        };
        if found.iter().collect::<BTreeSet<_>>().len() != found.len() {
            self.fail(format!("{label}: duplicate entries"));
        }
        found
    }

    /// Like [`Self::strings`], but an absent field is an empty list.
    fn optional<'v>(&mut self, owner: &'v Value, field: &str, label: &str) -> Vec<&'v str> {
        match owner.get(field) {
            Some(value) => self.strings(value, label, false),
            None => Vec::new(),
        }
    }

    fn board(&mut self, board: &Value) {
        if !board.is_object() {
            return self.fail("Board must be an object.");
        }
        if !count_is(&board["schema_version"], 1) {
            self.fail("Unsupported schema_version.");
        }
        if board["kind"] != "maelstrom-project-workstreams" {
            self.fail("Unsupported board kind.");
        }
        if board["executable"] != false {
            self.fail("Board must explicitly be non-executable.");
        }
        let vocabulary: BTreeSet<&str> = self
            .strings(&board["status_vocabulary"], "status_vocabulary", false)
            .into_iter()
            .collect();
        if vocabulary != BTreeSet::from(STATUSES) {
            self.fail("status_vocabulary must match the supported statuses.");
        }
        if let Some(document) = board.get("summary_document") {
            self.path(document, "summary_document", true);
        }
        let mut registry = None;
        match board.get("coordination") {
            None => {}
            Some(coordination) if coordination.is_object() => {
                if let Some(named) = coordination.get("claim_registry") {
                    registry = self.path(named, "coordination.claim_registry", true);
                }
            }
            Some(_) => self.fail("coordination must be an object"),
        }
        for source in self.optional(board, "source_lineage", "source_lineage") {
            self.path(&Value::from(source), "source_lineage", true);
        }
        let Some(rows) = board["workstreams"]
            .as_array()
            .filter(|rows| (1..=MAX_ROWS).contains(&rows.len()))
        else {
            return self.fail("workstreams must contain 1 to 500 records.");
        };
        let by_id = self.rows(rows);
        if let Some(registry) = registry {
            self.registry(&registry, &by_id);
        }
        if let Some(inventory) = board.get("archive_inventory").filter(|v| !v.is_null()) {
            self.archives(inventory, &by_id);
        }
        if let Some(games) = board.get("game_inventory").filter(|v| !v.is_null()) {
            self.games(games, &by_id);
        }
    }

    fn rows<'v>(&mut self, rows: &'v [Value]) -> BTreeMap<&'v str, &'v Value> {
        let mut by_id = BTreeMap::new();
        let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (index, row) in rows.iter().enumerate() {
            if !row.is_object() {
                self.fail(format!("workstreams[{index}]: expected object"));
                continue;
            }
            let Some(id) = text(&row["id"]).filter(|id| is_stable_id(id)) else {
                self.fail(format!("workstreams[{index}]: invalid stable id"));
                continue;
            };
            if by_id.insert(id, row).is_some() {
                self.fail(format!("{id}: duplicate id"));
            }
            for field in ["title", "track", "owner", "next_task"] {
                if text(&row[field]).is_none() {
                    self.fail(format!("{id}: missing {field}"));
                }
            }
            if !text(&row["status"]).is_some_and(|status| STATUSES.contains(&status)) {
                self.fail(format!("{id}: invalid status"));
            }
            if row["status"] == "in_progress" && row["owner"] == "unassigned" {
                self.fail(format!("{id}: in_progress needs an assigned owner"));
            }
            self.strings(
                &row["acceptance_criteria"],
                &format!("{id}.acceptance_criteria"),
                true,
            );
            let mut needs = self.optional(row, "depends_on", &format!("{id}.depends_on"));
            needs.extend(self.optional(row, "runtime_requires", &format!("{id}.runtime_requires")));
            graph.insert(id, needs);
            if !["review", "code", "offline", "live"]
                .iter()
                .all(|scope| text(&row["verification"][*scope]).is_some())
            {
                self.fail(format!(
                    "{id}: verification needs review/code/offline/live scopes"
                ));
            }
            self.evidence(&row["evidence"], id);
            for planned in self.optional(row, "planned_outputs", &format!("{id}.planned_outputs")) {
                self.path(
                    &Value::from(planned),
                    &format!("{id}.planned_outputs"),
                    false,
                );
            }
        }
        for (id, needs) in &graph {
            for need in needs {
                if !by_id.contains_key(need) {
                    self.fail(format!("{id}: unknown dependency {need}"));
                }
            }
        }
        let mut seen = BTreeMap::new();
        for id in graph.keys() {
            self.walk(id, &graph, &mut seen);
        }
        by_id
    }

    /// Depth-first cycle search; `seen[id]` is true while `id` is on the current path.
    fn walk<'v>(
        &mut self,
        id: &'v str,
        graph: &BTreeMap<&'v str, Vec<&'v str>>,
        seen: &mut BTreeMap<&'v str, bool>,
    ) {
        match seen.get(id) {
            Some(true) => return self.fail(format!("Dependency cycle includes {id}")),
            Some(false) => return,
            None => {}
        }
        seen.insert(id, true);
        for need in graph.get(id).into_iter().flatten() {
            if graph.contains_key(need) {
                self.walk(need, graph, seen);
            }
        }
        seen.insert(id, false);
    }

    fn evidence(&mut self, evidence: &Value, id: &str) {
        let Some(items) = evidence.as_array().filter(|items| !items.is_empty()) else {
            return self.fail(format!("{id}: nonempty evidence required"));
        };
        for item in items {
            if !item.is_object() {
                self.fail(format!("{id}: evidence must be an object"));
                continue;
            }
            if text(&item["kind"]).is_none() || text(&item["scope"]).is_none() {
                self.fail(format!("{id}: evidence needs kind and scope"));
            }
            if item["path_status"] != "existing" {
                self.fail(format!(
                    "{id}: evidence must be existing; use planned_outputs for future files"
                ));
            }
            self.path(&item["path"], &format!("{id}.evidence"), true);
        }
    }

    fn registry(&mut self, path: &Path, by_id: &BTreeMap<&str, &Value>) {
        let registry = match load_json(path) {
            Ok(registry) => registry,
            Err(why) => return self.fail(format!("Cannot read claim registry: {why}")),
        };
        let claims = registry["claims"].as_array();
        let Some(claims) = claims.filter(|_| {
            count_is(&registry["schema_version"], 1)
                && registry["kind"] == "maelstrom-task-claims"
                && registry["executable"] == false
        }) else {
            return self.fail("Unsupported claim registry schema");
        };
        let mut tasks = BTreeSet::new();
        let mut active = BTreeSet::new();
        for claim in claims {
            if !claim.is_object() {
                self.fail("Claim must be an object");
                continue;
            }
            if !text(&claim["task_id"]).is_some_and(|task| tasks.insert(task)) {
                self.fail("Missing or duplicate claim task_id");
            }
            if text(&claim["owner"]).is_none() {
                self.fail("Claim needs an owner");
            }
            if !text(&claim["workstream_id"]).is_some_and(|id| by_id.contains_key(id)) {
                self.fail("Claim references unknown workstream");
            }
            let state = claim["state"].as_str();
            if !matches!(state, Some("active" | "released")) {
                self.fail("Invalid claim state");
            }
            for owned in self.strings(&claim["owned_paths"], "claim.owned_paths", true) {
                let found = self.path(&Value::from(owned), "claim.owned_paths", false);
                if owned.contains(['*', '?', '[', ']']) || found.is_some_and(|p| p.is_dir()) {
                    self.fail("Claims must name exact files, not globs or directories");
                }
                if state == Some("active") && !active.insert(owned.to_lowercase()) {
                    self.fail(format!("Overlapping active claim: {owned}"));
                }
            }
        }
    }

    fn archives(&mut self, inventory: &Value, by_id: &BTreeMap<&str, &Value>) {
        if !inventory.is_object() {
            return self.fail("archive_inventory must be an object");
        }
        let (Some(entries), Some(nested)) = (
            inventory["root_archives"].as_array(),
            inventory["nested_archives"].as_array(),
        ) else {
            return self.fail("archive_inventory needs root_archives and nested_archives lists");
        };
        let historical = inventory["historical_distribution"].as_str();
        let mut names = Vec::new();
        let mut families = BTreeSet::new();
        let mut projects = BTreeSet::new();
        for entry in entries {
            if !entry.is_object() {
                self.fail("Invalid root archive record");
                continue;
            }
            let Some(name) = text(&entry["archive"]).filter(|name| {
                !name.contains(['/', '\\']) && is_archive_name(&name.to_lowercase())
            }) else {
                self.fail("Invalid root archive name");
                continue;
            };
            names.push(name);
            self.path(&Value::from(name), "root archive", false);
            match text(&entry["project_id"]) {
                None => self.fail("Missing or invalid root archive project_id"),
                Some(project) => {
                    if !projects.insert(project) {
                        self.fail("Missing or duplicate root archive project_id");
                    }
                }
            }
            if Some(name) != historical {
                match text(&entry["family_id"]) {
                    None => self.fail("Missing root archive family_id"),
                    Some(family) => drop(families.insert(family)),
                }
            }
            for id in self.strings(&entry["workstream_ids"], "archive workstream_ids", true) {
                if !by_id.contains_key(id) {
                    self.fail(format!("Archive references unknown workstream {id}"));
                }
            }
        }
        let listed: BTreeSet<&str> = names.iter().copied().collect();
        if listed.len() != names.len() {
            self.fail("Duplicate root archive names");
        }
        self.archive_folder(inventory, &listed);
        let has_historical = historical.is_some_and(|name| listed.contains(name));
        if !has_historical {
            self.fail("Historical distribution is not in root inventory");
        }
        let mut nested_names = Vec::new();
        for entry in nested {
            if !entry.is_object() {
                self.fail("Invalid nested archive record");
                continue;
            }
            self.path(&entry["path"], "nested archive", true);
            nested_names.extend(text(&entry["path"]));
        }
        if nested_names.iter().collect::<BTreeSet<_>>().len() != nested_names.len() {
            self.fail("Duplicate nested archive names");
        }
        let mut expected = vec![
            ("root_archive_count", names.len()),
            (
                "non_release_root_candidate_count",
                names.len() - usize::from(has_historical),
            ),
            ("non_release_root_family_count", families.len()),
            ("nested_non_release_count", nested.len()),
        ];
        match inventory["generated_release_count"].as_u64() {
            None => self.fail("Invalid generated_release_count"),
            Some(releases) => expected.push((
                "total_compressed_count",
                names.len() + nested.len() + releases as usize,
            )),
        }
        for (key, count) in expected {
            if !count_is(&inventory[key], count) {
                self.fail(format!("Archive count mismatch: {key}"));
            }
        }
    }

    /// Compares the inventory with the archive folder, which lives outside git.
    fn archive_folder(&mut self, inventory: &Value, listed: &BTreeSet<&str>) {
        let named = match inventory.get("archive_root") {
            None => Some("."),
            Some(value) => text(value).filter(|s| !s.contains(['\\', ':'])),
        };
        let Some(named) = named else {
            return self.fail("archive_root must be a relative POSIX path");
        };
        let folder = self.root.join(named);
        if !folder.is_dir() {
            if !self.allow_missing_local {
                self.fail(format!("Archive folder is missing: {named}"));
            }
            return;
        }
        let actual = fs::read_dir(&folder).and_then(|entries| {
            let mut actual = BTreeSet::new();
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_file() && is_archive_name(&name.to_lowercase()) {
                    actual.insert(name);
                }
            }
            Ok(actual)
        });
        match actual {
            Err(e) => self.fail(format!("Cannot read archive folder: {e}")),
            Ok(actual) => {
                if !actual.iter().map(String::as_str).eq(listed.iter().copied()) {
                    self.fail("Root archive inventory differs from current root files");
                }
            }
        }
    }

    fn games(&mut self, games: &Value, by_id: &BTreeMap<&str, &Value>) {
        if !games.is_object() {
            return self.fail("game_inventory must be an object");
        }
        let ids = self.strings(
            &games["workstream_ids"],
            "game_inventory.workstream_ids",
            false,
        );
        if !count_is(&games["count"], ids.len()) {
            self.fail("Game inventory count mismatch");
        }
        for id in &ids {
            if !by_id.contains_key(id) {
                self.fail(format!("Game inventory references unknown workstream {id}"));
            }
        }
        for track in ["fairground", "pet"] {
            let count = ids
                .iter()
                .filter(|id| by_id.get(*id).is_some_and(|row| row["track"] == track))
                .count();
            if !count_is(&games[format!("{track}_count")], count) {
                self.fail(format!("Game inventory track count mismatch: {track}"));
            }
        }
    }
}

fn is_archive_name(lower: &str) -> bool {
    ARCHIVE_SUFFIXES
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

/// Upper-case words joined by hyphens, at least two, starting with a letter: `CORE-RUN-01`.
fn is_stable_id(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_uppercase())
        && id.contains('-')
        && id.split('-').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        })
}

/// Structural errors in a parsed board whose paths are relative to `root`.
fn validate(board: &Value, root: &Path, allow_missing_local: bool) -> Result<Vec<String>, String> {
    let root = fs::canonicalize(root).map_err(|e| format!("resolve {}: {e}", root.display()))?;
    let mut validator = Validator {
        root: &root,
        allow_missing_local,
        retired: retired_paths(&root)?,
        errors: Vec::new(),
    };
    validator.board(board);
    Ok(validator.errors)
}

/// Released claims whose records do not match the checkout. `.local/` paths are runtime evidence.
fn claim_record_warnings(
    registry: &Value,
    root: &Path,
    tracked: &BTreeSet<String>,
    retired: &BTreeSet<String>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for claim in registry["claims"].as_array().into_iter().flatten() {
        if claim["state"] != "released" {
            continue;
        }
        let task = claim["task_id"].as_str().unwrap_or("None");
        if text(&claim["release_note"]).is_none() {
            warnings.push(format!("Released claim has no release_note: {task}"));
        }
        for owned in claim["owned_paths"].as_array().into_iter().flatten() {
            let Some(owned) = text(owned)
                .filter(|p| !p.starts_with(".local/") && !p.contains(['*', '?', '[', ']']))
            else {
                continue;
            };
            if !root.join(owned).exists() {
                if !retired.contains(owned) {
                    warnings.push(format!(
                        "Released claim {task} owns a missing path: {owned}"
                    ));
                }
            } else if !tracked.contains(owned) {
                warnings.push(format!(
                    "Released claim {task} owns an uncommitted path: {owned}"
                ));
            }
        }
    }
    warnings
}

fn check_with(
    root: &Path,
    board_path: &Path,
    allow_missing_local: bool,
    tracked: &dyn Fn() -> Result<BTreeSet<String>, String>,
) -> Result<BoardReport, String> {
    let board = load_json(board_path)?;
    let mut report = BoardReport {
        errors: validate(&board, root, allow_missing_local)?,
        warnings: Vec::new(),
        workstreams: board["workstreams"].as_array().map_or(0, Vec::len),
    };
    if report.errors.is_empty() {
        if let Some(named) = board["coordination"]["claim_registry"].as_str() {
            // A registry under `.local/` may be absent when that was allowed above.
            if root.join(named).is_file() {
                let registry = load_json(&root.join(named))?;
                let retired = retired_paths(root)?;
                report.warnings = claim_record_warnings(&registry, root, &tracked()?, &retired);
            }
        }
    }
    Ok(report)
}

/// Runs the gate on `board_path` for the repository at `root`. `Err` means it could not be run.
pub fn check_board(
    root: &Path,
    board_path: &Path,
    allow_missing_local: bool,
) -> Result<BoardReport, String> {
    check_with(root, board_path, allow_missing_local, &|| {
        Ok(tracked_files(root)?.into_iter().collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(label: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("boardgate-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(&base).expect("mkdir fixture");
            let fixture = Self(base);
            fixture.write("evidence.md", "Offline result only.\n");
            fixture
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, text).expect("write fixture");
        }

        fn errors(&self, board: &Value) -> Vec<String> {
            validate(board, &self.0, false).expect("validate")
        }

        fn reports(&self, board: &Value, needle: &str) -> bool {
            self.errors(board).iter().any(|e| e.contains(needle))
        }

        fn claims(&self, claims: Value) {
            let registry = json!({"schema_version": 1, "kind": "maelstrom-task-claims",
                "executable": false, "claims": claims});
            self.write("claims.json", &registry.to_string());
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn row(id: &str) -> Value {
        json!({"id": id, "title": "Small offline task", "track": "test", "status": "complete",
            "owner": "test-worker", "next_task": "Coordinator reviews this bounded result.",
            "acceptance_criteria": ["Recorded offline checks pass."], "depends_on": [],
            "runtime_requires": [],
            "verification": {"review": "available", "code": "present", "offline": "passed",
                "live": "not_qualified"},
            "evidence": [{"kind": "offline_report", "path": "evidence.md",
                "path_status": "existing", "scope": "Pure offline component only."}]})
    }

    fn board() -> Value {
        json!({"schema_version": 1, "kind": "maelstrom-project-workstreams", "executable": false,
            "status_vocabulary": STATUSES, "workstreams": [row("TEST-ONE")]})
    }

    fn claim(id: &str, path: &str, state: &str) -> Value {
        json!({"task_id": id, "owner": "worker", "workstream_id": "TEST-ONE", "state": state,
            "owned_paths": [path]})
    }

    #[test]
    fn workstream_records_are_checked() {
        let fixture = Fixture::new("rows");
        assert_eq!(fixture.errors(&board()), Vec::<String>::new());
        let broken = |edit: &dyn Fn(&mut Value), needle: &str| {
            let mut changed = board();
            edit(&mut changed);
            assert!(fixture.reports(&changed, needle), "{needle}");
        };
        broken(
            &|b| b["workstreams"][0]["depends_on"] = json!(["MISSING-TASK"]),
            "unknown dependency",
        );
        broken(
            &|b| {
                b["workstreams"] = json!([row("TEST-ONE"), row("TEST-TWO")]);
                b["workstreams"][0]["depends_on"] = json!(["TEST-TWO"]);
                b["workstreams"][1]["runtime_requires"] = json!(["TEST-ONE"]);
            },
            "cycle",
        );
        broken(
            &|b| b["workstreams"][0]["status"] = json!(["complete"]),
            "invalid status",
        );
        broken(
            &|b| b["workstreams"][0]["id"] = json!("TEST"),
            "invalid stable id",
        );
        broken(
            &|b| b["workstreams"] = json!([row("TEST-ONE"), row("TEST-ONE")]),
            "duplicate id",
        );
        broken(
            &|b| b["workstreams"][0]["evidence"][0]["path_status"] = json!("planned"),
            "use planned_outputs",
        );
        broken(
            &|b| b["workstreams"][0]["planned_outputs"] = json!(["../elsewhere.py"]),
            "repository-relative",
        );
        broken(&|b| b["workstreams"] = json!([]), "1 to 500");
        for path in [
            "../evidence.md",
            "/evidence.md",
            "C:/evidence.md",
            "\\\\host\\share",
            "folder/../evidence.md",
            "./evidence.md",
        ] {
            broken(
                &|b| b["workstreams"][0]["evidence"][0]["path"] = json!(path),
                "repository-relative",
            );
        }
        let mut empty = board();
        for (field, value) in [("next_task", json!("")), ("owner", json!(" "))] {
            empty["workstreams"][0][field] = value;
        }
        empty["workstreams"][0]["acceptance_criteria"] = json!([]);
        assert_eq!(fixture.errors(&empty).len(), 3);
        let mut flags = board();
        flags["schema_version"] = json!(true);
        flags["executable"] = json!(true);
        assert_eq!(fixture.errors(&flags).len(), 2);
        let mut planned = board();
        planned["workstreams"][0]["planned_outputs"] = json!(["future/new-file.py"]);
        assert_eq!(fixture.errors(&planned), Vec::<String>::new());
    }

    #[test]
    fn only_gitignored_local_evidence_may_be_absent() {
        let fixture = Fixture::new("local");
        let mut changed = board();
        changed["workstreams"][0]["evidence"][0]["path"] = json!(".local/absent.md");
        assert!(fixture.reports(&changed, "existing evidence is missing"));
        assert_eq!(validate(&changed, &fixture.0, true), Ok(Vec::new()));
        changed["workstreams"][0]["evidence"][0]["path"] = json!("not-created.md");
        assert_eq!(validate(&changed, &fixture.0, true).map(|e| e.len()), Ok(1));
    }

    #[test]
    fn a_link_out_of_the_repository_is_rejected() {
        let fixture = Fixture::new("link");
        fixture.write("repo/evidence.md", "x");
        fixture.write("outside/evidence.md", "x");
        let (target, link) = (
            fixture.0.join("outside"),
            fixture.0.join("repo").join("away"),
        );
        #[cfg(windows)]
        {
            // A junction needs no privilege, unlike a symbolic link.
            let done = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .expect("run mklink");
            assert!(done.status.success(), "mklink failed");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let mut changed = board();
        changed["workstreams"][0]["evidence"][0]["path"] = json!("away/evidence.md");
        let errors = validate(&changed, &fixture.0.join("repo"), false).expect("validate");
        let _ = fs::remove_dir(&link);
        assert_eq!(errors, ["TEST-ONE.evidence: path escapes repository"]);
    }

    #[test]
    fn claim_registry_is_checked() {
        let fixture = Fixture::new("registry");
        let mut named = board();
        named["coordination"] = json!({"claim_registry": "claims.json"});
        assert!(fixture.reports(&named, "coordination.claim_registry"));
        fixture.claims(json!([]));
        assert_eq!(fixture.errors(&named), Vec::<String>::new());
        fixture.claims(json!([
            claim("first", "future.py", "active"),
            claim("second", "FUTURE.py", "active")
        ]));
        assert!(fixture.reports(&named, "Overlapping active claim"));
        fixture.claims(json!([
            claim("first", "future.py", "released"),
            claim("second", "future.py", "active")
        ]));
        assert_eq!(fixture.errors(&named), Vec::<String>::new());
        let mut loose = claim("first", "tools/*.py", "active");
        loose["workstream_id"] = json!("MISSING-TASK");
        fixture.claims(json!([loose]));
        assert!(fixture.reports(&named, "unknown workstream"));
        assert!(fixture.reports(&named, "exact files"));
        fixture.write("claims.json", r#"{"claims": [], "claims": []}"#);
        assert!(fixture.reports(&named, "Duplicate JSON key: claims"));
    }

    #[test]
    fn released_claim_records_are_compared_with_the_checkout() {
        let fixture = Fixture::new("records");
        let mut named = board();
        named["coordination"] = json!({"claim_registry": "claims.json"});
        fixture.write("board.json", &named.to_string());
        let run = |claims: Value, tracked: &[&str]| {
            fixture.claims(claims);
            let tracked: BTreeSet<String> = tracked.iter().map(|p| p.to_string()).collect();
            check_with(&fixture.0, &fixture.0.join("board.json"), false, &|| {
                Ok(tracked.clone())
            })
            .expect("run")
        };
        let released = |path: &str, note: &str| {
            let mut claim = claim("T-1", path, "released");
            claim["release_note"] = json!(note);
            claim
        };
        let clean = run(json!([released("evidence.md", "done")]), &["evidence.md"]);
        assert_eq!(
            (clean.errors.len(), clean.warnings.len(), clean.workstreams),
            (0, 0, 1)
        );
        let bare = run(json!([released("evidence.md", " ")]), &["evidence.md"]);
        assert_eq!(bare.warnings, ["Released claim has no release_note: T-1"]);
        assert!(!bare.fails(false));
        assert!(bare.fails(true));
        let ghost = run(json!([released("tools/gone.py", "done")]), &[]);
        assert!(ghost.warnings[0].contains("missing path"));
        fixture.write(crate::retired::RECORD, "tools/gone.py => evidence.md\n");
        let retired = run(json!([released("tools/gone.py", "done")]), &[]);
        assert_eq!(retired.warnings, Vec::<String>::new());
        let lost = run(json!([released("tools/lost.py", "done")]), &[]);
        assert!(lost.warnings[0].contains("missing path"));
        let loose = run(json!([released("evidence.md", "done")]), &[]);
        assert!(loose.warnings[0].contains("uncommitted path"));
        let skipped = run(
            json!([
                released(".local/e.json", "done"),
                claim("W", "new.py", "active")
            ]),
            &[],
        );
        assert_eq!(skipped.warnings, Vec::<String>::new());
    }

    #[test]
    fn inventories_must_reconcile() {
        let fixture = Fixture::new("inventory");
        let mut stocked = board();
        for name in ["legacy.zip", "release.zip"] {
            fixture.write(name, "name fixture only");
        }
        stocked["archive_inventory"] = json!({"root_archive_count": 2,
            "non_release_root_candidate_count": 1, "non_release_root_family_count": 1,
            "nested_non_release_count": 0, "generated_release_count": 3,
            "total_compressed_count": 5, "historical_distribution": "release.zip",
            "nested_archives": [],
            "root_archives": [
                {"project_id": "a", "archive": "legacy.zip", "family_id": "a",
                    "workstream_ids": ["TEST-ONE"]},
                {"project_id": "b", "archive": "release.zip", "workstream_ids": ["TEST-ONE"]}]});
        assert_eq!(fixture.errors(&stocked), Vec::<String>::new());
        let mut changed = stocked.clone();
        changed["archive_inventory"]["total_compressed_count"] = json!(9);
        assert!(fixture.reports(&changed, "count mismatch"));
        changed["archive_inventory"]["archive_root"] = json!("absent-shelf");
        assert!(fixture.reports(&changed, "Archive folder is missing"));
        for bad in ["C:/x", "a\\b", ""] {
            changed["archive_inventory"]["archive_root"] = json!(bad);
            assert!(fixture.reports(&changed, "archive_root must be"), "{bad}");
        }
        fixture.write("new.zip", "new name");
        assert!(fixture.reports(&stocked, "differs from current root"));
        let mut games = board();
        games["game_inventory"] = json!({"count": 2, "fairground_count": 0, "pet_count": 1,
            "workstream_ids": ["TEST-ONE", "MISSING-GAME"]});
        assert!(fixture.reports(&games, "Game inventory references unknown"));
        assert!(fixture.reports(&games, "track count mismatch: pet"));
    }

    #[test]
    fn oversized_and_duplicate_key_boards_are_refused() {
        let fixture = Fixture::new("load");
        fixture.write("dup.json", r#"{"a": "x:\"y", "b": [{"a": 1}], "a": 2}"#);
        assert_eq!(
            load_json(&fixture.0.join("dup.json")),
            Err(String::from("Duplicate JSON key: a"))
        );
        fixture.write("ok.json", r#"{"a": {"a": ":"}, "b": [{"a": 1}, {"a": 2}]}"#);
        assert!(load_json(&fixture.0.join("ok.json")).is_ok());
        fixture.write("big.json", &format!("[{}0]", "0,".repeat(600_000)));
        assert_eq!(
            load_json(&fixture.0.join("big.json")),
            Err(String::from("Board exceeds 1 MiB."))
        );
    }
}
