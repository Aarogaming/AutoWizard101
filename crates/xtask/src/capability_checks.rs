//! Capability audit gate for `research/maelstrom-capabilities.json`. It only reads.
//!
//! The inventory is a partial, non-executable map from workflow families to source anchors and
//! evidence files. The gate checks its shape and that every reference still exists. It cannot tell
//! whether a described capability works, so it refuses any row that claims installed or live
//! qualification. Nothing named in the inventory is run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::board_checks::duplicate_key;
use crate::retired::retired_paths;

/// Where the audited inventory lives, relative to the repository root.
pub const INVENTORY: &str = "research/maelstrom-capabilities.json";
const MAX_INVENTORY_BYTES: u64 = 256 * 1024;
const DECK_STATUSES: [&str; 5] = [
    "not-applicable",
    "not-connected",
    "library-only",
    "bound-limited",
    "shared-service",
];
const ROW_FIELDS: &str = "id title scope source_refs callable_surfaces limits deck_binding \
                          verification evidence next_gap related";

/// How much source text one run may read while looking for anchors.
#[derive(Debug, Clone, Copy)]
pub struct ReadBudget {
    /// Largest single source file.
    pub per_source: u64,
    /// All source files together.
    pub total: u64,
}

impl Default for ReadBudget {
    fn default() -> Self {
        Self {
            per_source: 1024 * 1024,
            total: 8 * 1024 * 1024,
        }
    }
}

/// Reads a bounded inventory, refusing duplicate keys.
pub fn load_inventory(path: &Path) -> Result<Value, String> {
    load_bounded_json(path, MAX_INVENTORY_BYTES, "Inventory")
}

/// Reads JSON of at most `maximum` bytes, refusing duplicate keys. `label` names an oversize file.
pub(crate) fn load_bounded_json(path: &Path, maximum: u64, label: &str) -> Result<Value, String> {
    let file = fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut raw = Vec::new();
    file.take(maximum + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if raw.len() as u64 > maximum {
        return Err(format!("{label} exceeds {} KiB.", maximum / 1024));
    }
    let text = std::str::from_utf8(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
    let value = serde_json::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
    match duplicate_key(text) {
        Some(key) => Err(format!("Duplicate JSON key: {key}")),
        None => Ok(value),
    }
}

fn text(value: &Value, maximum: usize) -> Option<&str> {
    value.as_str().filter(|s| {
        let length = s.trim().chars().count();
        length > 0 && length <= maximum
    })
}

fn is_normalized(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && !path.chars().any(|c| u32::from(c) < 32)
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// `audit.` followed by lower-case words joined by single hyphens, the first starting a letter.
fn is_audit_id(id: &str) -> bool {
    let plain = |word: &str| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    id.strip_prefix("audit.").is_some_and(|name| {
        name.starts_with(|c: char| c.is_ascii_lowercase()) && name.split('-').all(plain)
    })
}

fn is_calendar_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    if bytes.len() != 10
        || !bytes.iter().enumerate().all(|(at, b)| match at {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
    {
        return false;
    }
    let number = |from: usize, to: usize| {
        bytes[from..to]
            .iter()
            .fold(0u32, |sum, b| sum * 10 + u32::from(b - b'0'))
    };
    let (year, month, day) = (number(0, 4), number(5, 7), number(8, 10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    year >= 1 && day >= 1 && day <= days
}

struct Audit<'a> {
    /// Canonical repository root.
    root: &'a Path,
    budget: ReadBudget,
    /// Deliberately removed files that older records may still name.
    retired: BTreeSet<String>,
    errors: Vec<String>,
    /// `None` marks a file that was too large or not UTF-8, reported once.
    sources: BTreeMap<PathBuf, Option<String>>,
    source_bytes: u64,
}

impl Audit<'_> {
    fn fail(&mut self, error: impl Into<String>) {
        self.errors.push(error.into());
    }

    fn require_text(&mut self, value: &Value, error: String) {
        if text(value, 1200).is_none() {
            self.fail(error);
        }
    }

    /// An object with exactly the space-separated `fields`.
    fn shape(&mut self, value: &Value, fields: &str, label: &str) -> bool {
        let expected: BTreeSet<&str> = fields.split_whitespace().collect();
        let matches = value.as_object().is_some_and(|object| {
            object.keys().map(String::as_str).collect::<BTreeSet<_>>() == expected
        });
        if !matches {
            self.fail(format!("{label}: invalid fields/object"));
        }
        matches
    }

    /// The resolved file, or `None` after recording why the reference is unusable.
    fn path(&mut self, value: &Value, label: &str) -> Option<PathBuf> {
        let Some(value) = text(value, 240) else {
            self.fail(format!("{label}: invalid path"));
            return None;
        };
        if !is_normalized(value) {
            self.fail(format!(
                "{label}: path must be normalized and repository-relative"
            ));
            return None;
        }
        // Resolved before reading, so a link cannot lead outside the repository.
        match fs::canonicalize(self.root.join(value)) {
            Ok(found) if !found.starts_with(self.root) => {
                self.fail(format!("{label}: path escapes repository"));
            }
            Ok(found) if !found.is_file() => self.fail(format!("{label}: path is not a file")),
            Ok(found) => return Some(found),
            Err(_) if self.retired.contains(value) => {}
            Err(_) => self.fail(format!("{label}: missing or invalid reference: {value}")),
        }
        None
    }

    /// A source reference is a file and a literal substring that must still be in it.
    fn source(&mut self, reference: &Value, label: &str) {
        if !self.shape(reference, "path anchor", label) {
            return;
        }
        let path = self.path(&reference["path"], label);
        let Some(anchor) = text(&reference["anchor"], 256) else {
            self.fail(format!("{label}: invalid anchor"));
            return;
        };
        let Some(path) = path else {
            return;
        };
        if !self.sources.contains_key(&path) {
            if self.source_bytes >= self.budget.total {
                self.fail(format!("{label}: total source-read budget exceeded"));
                return;
            }
            let allowance = self
                .budget
                .per_source
                .min(self.budget.total - self.source_bytes);
            let mut raw = Vec::new();
            let read = fs::File::open(&path)
                .and_then(|file| file.take(allowance + 1).read_to_end(&mut raw));
            self.source_bytes += raw.len() as u64;
            let source = if read.is_ok() && raw.len() as u64 > allowance {
                self.fail(format!("{label}: source-read budget exceeded"));
                None
            } else {
                match read.ok().and_then(|_| String::from_utf8(raw).ok()) {
                    Some(source) => Some(source),
                    None => {
                        self.fail(format!("{label}: cannot read UTF-8 source"));
                        None
                    }
                }
            };
            self.sources.insert(path.clone(), source);
        }
        let missing = self.sources.get(&path).is_some_and(|source| {
            source
                .as_ref()
                .is_some_and(|s| !s.trim_start_matches('\u{feff}').contains(anchor))
        });
        if missing {
            self.fail(format!("{label}: source anchor missing: {anchor}"));
        }
    }

    /// A list of `minimum` to 8 non-blank strings; empty when it is unusable.
    fn strings<'v>(&mut self, value: &'v Value, label: &str, minimum: usize) -> Vec<&'v str> {
        let Some(list) = value
            .as_array()
            .filter(|list| (minimum..=8).contains(&list.len()))
        else {
            self.fail(format!("{label}: invalid list size/type"));
            return Vec::new();
        };
        let Some(found) = list
            .iter()
            .map(|item| text(item, 1200))
            .collect::<Option<Vec<_>>>()
        else {
            self.fail(format!("{label}: expected nonempty strings"));
            return Vec::new();
        };
        if found.iter().collect::<BTreeSet<_>>().len() != found.len() {
            self.fail(format!("{label}: duplicate entries"));
        }
        found
    }

    fn inventory(&mut self, inventory: &Value) {
        let fields = "schema_version kind executable audit_date coverage verification_boundary \
                      capabilities";
        if !self.shape(inventory, fields, "inventory") {
            return;
        }
        if inventory["schema_version"].as_u64() != Some(1) {
            self.fail("Unsupported schema_version.");
        }
        if inventory["kind"] != "maelstrom-capability-audit" {
            self.fail("Unsupported inventory kind.");
        }
        if inventory["executable"] != Value::Bool(false) {
            self.fail("Inventory must explicitly be non-executable.");
        }
        if !inventory["audit_date"]
            .as_str()
            .is_some_and(is_calendar_date)
        {
            self.fail("Invalid audit_date.");
        }
        if inventory["coverage"] != "selected-workflow-families-not-exhaustive" {
            self.fail("Coverage must explicitly remain partial.");
        }
        self.require_text(
            &inventory["verification_boundary"],
            String::from("Missing verification_boundary."),
        );
        let Some(rows) = inventory["capabilities"]
            .as_array()
            .filter(|rows| (1..=64).contains(&rows.len()))
        else {
            self.fail("capabilities must contain 1 to 64 records.");
            return;
        };
        let mut ids = BTreeSet::new();
        let mut links = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let mut label = format!("capabilities[{index}]");
            if !self.shape(row, ROW_FIELDS, &label) {
                continue;
            }
            match text(&row["id"], 80).filter(|id| is_audit_id(id)) {
                Some(id) => {
                    label = id.to_string();
                    if !ids.insert(label.clone()) {
                        self.fail(format!("{label}: duplicate id"));
                    }
                }
                None => self.fail(format!("{label}: invalid audit id")),
            }
            let related = self.row(row, &label);
            links.extend(related.into_iter().map(|target| (label.clone(), target)));
        }
        for (id, target) in links {
            if !ids.contains(target) || id == target {
                self.fail(format!("{id}: invalid related reference: {target}"));
            }
        }
    }

    /// Checks one record's fields and returns the ids it points at.
    fn row<'v>(&mut self, row: &'v Value, label: &str) -> Vec<&'v str> {
        for field in ["title", "scope", "next_gap"] {
            self.require_text(&row[field], format!("{label}: invalid {field}"));
        }
        for field in ["callable_surfaces", "limits"] {
            self.strings(&row[field], &format!("{label}.{field}"), 1);
        }
        match row["source_refs"]
            .as_array()
            .filter(|refs| (1..=6).contains(&refs.len()))
        {
            Some(refs) => refs
                .iter()
                .for_each(|reference| self.source(reference, label)),
            None => self.fail(format!("{label}: expected 1 to 6 source_refs")),
        }
        let deck = &row["deck_binding"];
        if self.shape(deck, "status detail", &format!("{label}.deck_binding")) {
            if !deck["status"]
                .as_str()
                .is_some_and(|status| DECK_STATUSES.contains(&status))
            {
                self.fail(format!("{label}: invalid deck status"));
            }
            self.require_text(&deck["detail"], format!("{label}: missing deck detail"));
        }
        let verification = &row["verification"];
        if self.shape(
            verification,
            "source installed live",
            &format!("{label}.verification"),
        ) && (verification["source"] != "present"
            || verification["installed"] != "not-assessed"
            || verification["live"] != "not-assessed")
        {
            self.fail(format!(
                "{label}: source audit cannot grant installation/live qualification"
            ));
        }
        match row["evidence"]
            .as_array()
            .filter(|evidence| (1..=8).contains(&evidence.len()))
        {
            Some(evidence) => {
                let at = format!("{label}.evidence");
                for item in evidence {
                    if self.shape(item, "path scope", &at) {
                        self.path(&item["path"], &at);
                        self.require_text(
                            &item["scope"],
                            format!("{label}: missing evidence scope"),
                        );
                    }
                }
            }
            None => self.fail(format!("{label}: expected 1 to 8 evidence entries")),
        }
        self.strings(&row["related"], &format!("{label}.related"), 0)
    }
}

/// Every defect in `inventory` against the repository at `root`.
pub fn validate(inventory: &Value, root: &Path, budget: ReadBudget) -> Result<Vec<String>, String> {
    let root = fs::canonicalize(root).map_err(|e| format!("resolve {}: {e}", root.display()))?;
    let mut audit = Audit {
        root: &root,
        budget,
        retired: retired_paths(&root)?,
        errors: Vec::new(),
        sources: BTreeMap::new(),
        source_bytes: 0,
    };
    audit.inventory(inventory);
    Ok(audit.errors)
}

/// Checks the repository's inventory and returns how many records it holds.
pub fn verify(root: &Path) -> Result<usize, String> {
    let inventory = load_inventory(&root.join(INVENTORY))?;
    let errors = validate(&inventory, root, ReadBudget::default())?;
    if !errors.is_empty() {
        return Err(format!("capability audit invalid:\n{}", errors.join("\n")));
    }
    Ok(inventory["capabilities"].as_array().map_or(0, Vec::len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(label: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("capability-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(base.join("repo/folder")).expect("mkdir fixture");
            fs::write(
                base.join("repo/source.rs"),
                "panic!(\"never run\");\nfn source_anchor() {}\n",
            )
            .expect("write source");
            fs::write(base.join("repo/evidence.md"), "Scoped evidence.\n").expect("write evidence");
            Self(base)
        }

        fn root(&self) -> PathBuf {
            self.0.join("repo")
        }

        fn errors(&self, inventory: &Value) -> Vec<String> {
            validate(inventory, &self.root(), ReadBudget::default()).expect("validate")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // The junction goes first, so removal never follows it.
            let _ = fs::remove_dir(self.0.join("repo/away"));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn row(id: &str) -> Value {
        json!({
            "id": id,
            "title": "Example",
            "scope": "Shared framework",
            "source_refs": [{"path": "source.rs", "anchor": "fn source_anchor("}],
            "callable_surfaces": ["Example callable, not invoked"],
            "limits": ["Source only"],
            "deck_binding": {"status": "not-connected", "detail": "Not a deck adapter."},
            "verification": {"source": "present", "installed": "not-assessed", "live": "not-assessed"},
            "evidence": [{"path": "evidence.md", "scope": "Historical scope only."}],
            "next_gap": "Qualify independently.",
            "related": []
        })
    }

    fn inventory(rows: Vec<Value>) -> Value {
        json!({
            "schema_version": 1,
            "kind": "maelstrom-capability-audit",
            "executable": false,
            "audit_date": "2026-11-11",
            "coverage": "selected-workflow-families-not-exhaustive",
            "verification_boundary": "Source only; tests and live outcomes not assessed.",
            "capabilities": rows
        })
    }

    fn one() -> Value {
        inventory(vec![row("audit.example")])
    }

    fn has(errors: &[String], part: &str) -> bool {
        errors.iter().any(|e| e.contains(part))
    }

    #[test]
    fn a_sound_inventory_passes_with_a_cross_reference() {
        let fixture = Fixture::new("sound");
        assert_eq!(fixture.errors(&one()), Vec::<String>::new());
        let mut two = inventory(vec![row("audit.example"), row("audit.second-2")]);
        two["capabilities"][0]["related"] = json!(["audit.second-2"]);
        assert_eq!(fixture.errors(&two), Vec::<String>::new());
    }

    #[test]
    fn boundaries_ids_and_unknown_fields_are_refused() {
        let fixture = Fixture::new("bounds");
        let mut open = one();
        open["executable"] = json!(true);
        open["coverage"] = json!("everything");
        assert_eq!(fixture.errors(&open).len(), 2);

        let mut smuggled = one();
        smuggled["capabilities"][0]["execute"] = json!("arbitrary-command");
        assert!(has(&fixture.errors(&smuggled), "invalid fields"));

        let mut twice = inventory(vec![row("audit.example"), row("audit.example")]);
        twice["capabilities"][0]["related"] = json!(["audit.missing", "audit.example"]);
        let errors = fixture.errors(&twice);
        assert!(has(&errors, "duplicate id"));
        assert!(has(&errors, "invalid related reference: audit.missing"));
        assert!(has(&errors, "invalid related reference: audit.example"));

        for id in [
            "example",
            "audit.",
            "audit.9x",
            "audit.a--b",
            "audit.A",
            "audit.a-",
        ] {
            assert!(
                has(
                    &fixture.errors(&inventory(vec![row(id)])),
                    "invalid audit id"
                ),
                "{id}"
            );
        }
        let mut promoted = one();
        promoted["capabilities"][0]["verification"]["live"] = json!("qualified");
        assert!(has(&fixture.errors(&promoted), "cannot grant"));
        assert!(has(
            &fixture.errors(&inventory(vec![row("audit.example"); 65])),
            "1 to 64"
        ));
    }

    #[test]
    fn dates_versions_and_wrong_types_are_reported() {
        let fixture = Fixture::new("types");
        for date in [
            "2026-99-99",
            "2026-02-29",
            "2026-1-1",
            "20261111",
            "0000-01-01",
        ] {
            let mut bad = one();
            bad["audit_date"] = json!(date);
            assert!(has(&fixture.errors(&bad), "audit_date"), "{date}");
        }
        let mut leap = one();
        leap["audit_date"] = json!("2028-02-29");
        assert!(fixture.errors(&leap).is_empty());

        for version in [json!(true), json!(1.0), json!(2)] {
            let mut bad = one();
            bad["schema_version"] = version;
            assert!(has(&fixture.errors(&bad), "schema_version"));
        }
        for (field, value) in [
            ("id", json!([])),
            ("source_refs", json!("bad")),
            ("related", json!([{}])),
            ("deck_binding", json!({"status": [], "detail": "bad"})),
            ("evidence", json!([null])),
            ("verification", Value::Null),
            ("limits", json!(["same", "same"])),
            ("title", json!("   ")),
        ] {
            let mut bad = one();
            bad["capabilities"][0][field] = value;
            assert!(!fixture.errors(&bad).is_empty(), "{field}");
        }
        assert!(!fixture.errors(&json!([])).is_empty());
    }

    #[test]
    fn references_must_be_normalized_files_inside_the_repository() {
        let fixture = Fixture::new("paths");
        let with = |path: &str| {
            let mut bad = one();
            bad["capabilities"][0]["source_refs"][0]["path"] = json!(path);
            fixture.errors(&bad)
        };
        for path in [
            "../source.rs",
            "/source.rs",
            "C:/source.rs",
            "./source.rs",
            "a//b",
            "a\\b",
            "source.rs/",
        ] {
            assert!(has(&with(path), "normalized"), "{path}");
        }
        assert!(has(&with("folder"), "not a file"));
        assert!(has(&with("gone.rs"), "missing or invalid reference"));

        let outside = fixture.0.join("outside");
        fs::create_dir_all(&outside).expect("mkdir outside");
        fs::write(outside.join("source.rs"), "fn source_anchor() {}\n").expect("write outside");
        let away = fixture.root().join("away");
        #[cfg(windows)]
        {
            // A junction needs no privilege, unlike a symbolic link.
            let done = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&away)
                .arg(&outside)
                .output()
                .expect("run mklink");
            assert!(done.status.success(), "mklink failed");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &away).expect("symlink");
        assert!(has(&with("away/source.rs"), "escapes repository"));

        let mut absent = one();
        absent["capabilities"][0]["source_refs"][0]["anchor"] = json!("no_such_function");
        assert!(has(&fixture.errors(&absent), "source anchor missing"));
    }

    #[test]
    fn source_reading_stays_within_its_budget() {
        let fixture = Fixture::new("budget");
        for budget in [
            ReadBudget {
                per_source: 8,
                total: 1024,
            },
            ReadBudget {
                per_source: 1024,
                total: 8,
            },
        ] {
            let errors = validate(&one(), &fixture.root(), budget).expect("validate");
            assert!(has(&errors, "source-read budget exceeded"), "{errors:?}");
        }
        fs::write(fixture.root().join("source.rs"), [0xff, 0xfe]).expect("write bytes");
        assert!(has(&fixture.errors(&one()), "cannot read UTF-8"));
    }

    #[test]
    fn unreadable_inventories_fail_and_the_repository_inventory_passes() {
        let fixture = Fixture::new("load");
        let path = fixture.0.join("inventory.json");
        for bad in [r#"{"x":1,"x":2}"#, r#"{"x":NaN}"#, r#"{"x":Infinity}"#, "{"] {
            fs::write(&path, bad).expect("write");
            assert!(load_inventory(&path).is_err(), "{bad}");
        }
        fs::write(&path, vec![b' '; MAX_INVENTORY_BYTES as usize + 1]).expect("write");
        assert!(load_inventory(&path).is_err_and(|e| e.contains("exceeds")));
        assert!(verify(&fixture.root()).is_err());

        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(verify(&repo).expect("repository inventory") >= 20);
        let inventory = load_inventory(&repo.join(INVENTORY)).expect("load");
        let status = |id: &str| {
            inventory["capabilities"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["id"] == id))
                .map(|row| row["deck_binding"]["status"].clone())
        };
        assert_eq!(status("audit.pet-dance"), Some(json!("library-only")));
        assert_eq!(status("audit.combat"), Some(json!("library-only")));
        assert_eq!(status("audit.sign-in"), Some(json!("not-connected")));
    }
}
