//! Gate for the Wizard101 integration plan, `research/w101-integration-map.json`. It only reads.
//!
//! The plan maps every cataloged legacy archive to a strategy, and orders the work that would have
//! to land before any operation could run. The gate checks that coverage and those references, and
//! refuses a plan that calls itself executable or an operation scheduler-ready. It stops at the
//! first defect. Nothing named in the plan is run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::capability_checks::load_bounded_json;
use crate::retired::retired_paths;

/// Where the audited plan lives, relative to the repository root.
pub const PLAN: &str = "research/w101-integration-map.json";
/// The plan and its catalog are about 30 KiB each; this only stops a runaway file.
const MAX_BYTES: u64 = 1024 * 1024;
const STRATEGIES: [&str; 7] = [
    "native-reuse",
    "repair-native",
    "adapt-teacher",
    "keep-optional-bridge",
    "data-import",
    "reference-only",
    "defer",
];
const BACKENDS: [&str; 3] = ["native", "legacy-teacher", "optional-worker"];
/// Work packages every game-writing operation must come after: ownership, capture and Idle cleanup.
const LIVE_PREREQUISITES: [&str; 3] = ["w01", "w02", "w03"];
/// The largest queue the plan may propose.
const MAX_QUEUE: u64 = 32;

/// What a sound plan holds.
#[derive(Debug)]
pub struct Summary {
    pub archives: usize,
    pub sources: usize,
    pub capabilities: usize,
    pub operations: usize,
    /// Work package ids, every one after the packages it depends on.
    pub order: Vec<String>,
}

/// Entries in file order, each with its unique id.
type Rows<'a> = Vec<(&'a str, &'a Value)>;
/// For each work package, itself and everything it depends on.
type Ancestors<'a> = BTreeMap<&'a str, BTreeSet<&'a str>>;

fn require(condition: bool, message: impl FnOnce() -> String) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message())
    }
}

fn nonblank(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

/// An existing file named relative to the repository, still inside it once links are resolved.
fn local_file(root: &Path, value: &Value) -> Result<PathBuf, String> {
    let Some(name) = value.as_str().filter(|s| !s.is_empty()) else {
        return Err(String::from("File reference must be a string"));
    };
    let rooted = name.starts_with(['/', '\\']) || name.chars().nth(1) == Some(':');
    require(
        !rooted && !name.split(['/', '\\']).any(|p| p == ".."),
        || format!("File reference must be repository-relative: {name}"),
    )?;
    let missing = || format!("Missing evidence file: {name}");
    let root = fs::canonicalize(root).map_err(|e| format!("resolve {}: {e}", root.display()))?;
    let found = fs::canonicalize(root.join(name)).map_err(|_| missing())?;
    require(found.starts_with(&root), || {
        format!("File escapes checkout: {name}")
    })?;
    require(found.is_file(), missing)?;
    Ok(found)
}

fn local_files(root: &Path, list: &Value, otherwise: &str) -> Result<(), String> {
    let Some(list) = list.as_array().filter(|list| !list.is_empty()) else {
        return Err(otherwise.to_string());
    };
    // A deliberately removed file stays nameable as past evidence.
    let retired = retired_paths(root)?;
    list.iter()
        .filter(|path| !path.as_str().is_some_and(|name| retired.contains(name)))
        .try_for_each(|path| local_file(root, path).map(drop))
}

fn rows_by_id<'a>(rows: &'a Value, name: &str) -> Result<Rows<'a>, String> {
    let Some(rows) = rows.as_array().filter(|rows| !rows.is_empty()) else {
        return Err(format!("{name} must be a nonempty list"));
    };
    let mut seen = BTreeSet::new();
    let mut found = Vec::with_capacity(rows.len());
    for row in rows {
        require(row.is_object(), || format!("Invalid {name} entry"))?;
        let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else {
            return Err(format!("Missing {name} ID"));
        };
        require(seen.insert(id), || format!("Duplicate {name} ID: {id}"))?;
        found.push((id, row));
    }
    Ok(found)
}

fn ids<'a>(rows: &Rows<'a>) -> BTreeSet<&'a str> {
    rows.iter().map(|(id, _)| *id).collect()
}

/// The distinct `known` names listed in `row[field]`.
fn references<'a>(
    id: &str,
    row: &'a Value,
    field: &str,
    known: &BTreeSet<&str>,
    allow_empty: bool,
) -> Result<BTreeSet<&'a str>, String> {
    let Some(values) = row[field].as_array() else {
        return Err(format!("{id}: {field} must be a list"));
    };
    require(allow_empty || !values.is_empty(), || {
        format!("{id}: empty {field}")
    })?;
    let Some(names) = values.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
        return Err(format!("Invalid {field} reference"));
    };
    let distinct: BTreeSet<&str> = names.iter().copied().collect();
    require(distinct.len() == names.len(), || {
        format!("{id}: duplicate {field}")
    })?;
    let unknown: Vec<String> = distinct
        .iter()
        .filter(|name| !known.contains(*name))
        .map(|name| format!("'{name}'"))
        .collect();
    require(unknown.is_empty(), || {
        format!("{id}: unknown {field}: [{}]", unknown.join(", "))
    })?;
    Ok(distinct)
}

/// Orders the work packages and records, for each, itself and everything it depends on.
fn work_order<'a>(work: &Rows<'a>) -> Result<(Vec<String>, Ancestors<'a>), String> {
    let known = ids(work);
    let mut dependencies = BTreeMap::new();
    for &(id, row) in work {
        dependencies.insert(id, references(id, row, "depends_on", &known, true)?);
        require(
            row["done_when"]
                .as_array()
                .is_some_and(|list| !list.is_empty() && list.iter().all(nonblank)),
            || format!("{id}: missing acceptance criteria"),
        )?;
    }
    let mut order = Vec::new();
    let mut ancestors = Ancestors::new();
    while order.len() < work.len() {
        let ready: Vec<&str> = dependencies
            .iter()
            .filter(|(id, needs)| {
                !ancestors.contains_key(*id) && needs.iter().all(|n| ancestors.contains_key(n))
            })
            .map(|(id, _)| *id)
            .collect();
        require(!ready.is_empty(), || {
            String::from("Work dependencies contain a cycle")
        })?;
        for id in ready {
            let mut inherited = BTreeSet::from([id]);
            for needed in &dependencies[id] {
                inherited.extend(ancestors.get(needed).into_iter().flatten());
            }
            ancestors.insert(id, inherited);
            order.push(id.to_string());
        }
    }
    Ok((order, ancestors))
}

fn check_defaults(defaults: &Value) -> Result<(), String> {
    require(defaults.is_object(), || {
        String::from("Missing resource defaults")
    })?;
    for (field, expected) in [
        ("live_input_owners", json!(1)),
        ("analysis_workers", json!(1)),
        ("models_loaded_by_default", json!(0)),
        ("training_during_live_gameplay", json!(false)),
        ("unbounded_repeats", json!(false)),
        (
            "live_restart_resume",
            json!("require-new-preflight-and-explicit-resume"),
        ),
        (
            "between_live_w101_tests",
            json!("verify-native-idle-through-screen-menu"),
        ),
        (
            "unknown_outcome",
            json!("preserve-evidence-and-pause-dependent-live-work"),
        ),
    ] {
        require(defaults[field] == expected, || {
            format!("Unexpected lightweight/ownership default: {field}")
        })?;
    }
    require(
        defaults["queue_limit_proposed"]
            .as_u64()
            .is_some_and(|limit| (1..=MAX_QUEUE).contains(&limit)),
        || format!("Proposed queue must be bounded at {MAX_QUEUE}"),
    )
}

/// Checks `plan` and its `catalog` against the repository at `root`.
pub fn validate(plan: &Value, catalog: &Value, root: &Path) -> Result<Summary, String> {
    require(plan.is_object(), || String::from("Plan must be an object"))?;
    require(plan["schema_version"].as_u64() == Some(1), || {
        String::from("Unsupported plan schema")
    })?;
    require(plan["kind"] == "integration-plan", || {
        String::from("Not an integration plan")
    })?;
    require(plan["executable"] == Value::Bool(false), || {
        String::from("Plan must remain non-executable")
    })?;
    local_file(root, &plan["catalog"])?;
    require(catalog.is_object(), || {
        String::from("Catalog must be an object")
    })?;
    let archives = rows_by_id(&catalog["entries"], "catalog")?;
    let capabilities = rows_by_id(&plan["capabilities"], "capabilities")?;
    let sources = rows_by_id(&plan["sources"], "sources")?;
    let operations = rows_by_id(&plan["operations"], "operations")?;
    let work = rows_by_id(&plan["work_packages"], "work packages")?;

    let archive_ids = ids(&archives);
    let capability_ids = ids(&capabilities);
    let strategies = BTreeSet::from(STRATEGIES);
    let mut covered = Vec::new();
    for &(id, source) in &sources {
        references(id, source, "strategy", &strategies, false)?;
        references(id, source, "capabilities", &capability_ids, false)?;
        let archive = &source["catalog_id"];
        if archive.is_null() {
            local_files(root, &source["evidence"], "Extra source needs evidence")?;
        } else {
            let Some(archive) = archive.as_str().filter(|a| archive_ids.contains(a)) else {
                let shown = archive
                    .as_str()
                    .map_or_else(|| archive.to_string(), str::to_string);
                return Err(format!("Unknown catalog ID: {shown}"));
            };
            covered.push(archive);
        }
    }
    covered.sort_unstable();
    require(covered.iter().eq(archive_ids.iter()), || {
        String::from("Every catalog archive must have exactly one source mapping")
    })?;
    for &(_, capability) in &capabilities {
        local_files(
            root,
            &capability["existing"],
            "Capability needs existing evidence",
        )?;
    }

    let (order, ancestors) = work_order(&work)?;
    let source_ids = ids(&sources);
    let backends = BTreeSet::from(BACKENDS);
    for &(id, operation) in &operations {
        references(id, operation, "providers", &source_ids, false)?;
        let needed = references(id, operation, "capabilities", &capability_ids, false)?;
        references(id, operation, "backends", &backends, false)?;
        let gate = &operation["gate"];
        let Some(behind) = gate.as_str().and_then(|gate| ancestors.get(gate)) else {
            let shown = match gate {
                Value::Null => String::from("None"),
                Value::String(name) => name.clone(),
                other => other.to_string(),
            };
            return Err(format!("{id}: unknown gate {shown}"));
        };
        require(operation["scheduler_ready"] == Value::Bool(false), || {
            format!("{id}: plan cannot assert scheduler readiness")
        })?;
        let Some(writes) = operation["writes_game"].as_bool() else {
            return Err(String::from("writes_game must be boolean"));
        };
        if writes {
            require(
                LIVE_PREREQUISITES.iter().all(|p| behind.contains(p)),
                || format!("{id}: live gate needs ownership, capture and Idle cleanup"),
            )?;
            require(needed.contains("target-input"), || {
                format!("{id}: live operation needs target-input")
            })?;
        }
        require(nonblank(&operation["outcome"]), || {
            String::from("Missing outcome criterion")
        })?;
    }
    check_defaults(&plan["defaults"])?;
    Ok(Summary {
        archives: archives.len(),
        sources: sources.len(),
        capabilities: capabilities.len(),
        operations: operations.len(),
        order,
    })
}

/// Checks the repository's plan against the catalog it names.
pub fn verify(root: &Path) -> Result<Summary, String> {
    let failed = |why| format!("Integration map failed: {why}");
    let plan = load_bounded_json(&root.join(PLAN), MAX_BYTES, "Plan").map_err(failed)?;
    let catalog = local_file(root, &plan["catalog"]).map_err(failed)?;
    let catalog = load_bounded_json(&catalog, MAX_BYTES, "Catalog").map_err(failed)?;
    validate(&plan, &catalog, root).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn baseline() -> (Value, Value) {
        let root = repository();
        let plan = load_bounded_json(&root.join(PLAN), MAX_BYTES, "Plan").expect("plan");
        let catalog = local_file(&root, &plan["catalog"]).expect("catalog file");
        let catalog = load_bounded_json(&catalog, MAX_BYTES, "Catalog").expect("catalog");
        (plan, catalog)
    }

    /// The error the repository plan produces after `change`.
    fn refusal(change: impl FnOnce(&mut Value)) -> String {
        let (mut plan, catalog) = baseline();
        change(&mut plan);
        validate(&plan, &catalog, &repository()).expect_err("must be refused")
    }

    fn first(plan: &Value, list: &str, wanted: impl Fn(&Value) -> bool) -> usize {
        plan[list]
            .as_array()
            .and_then(|rows| rows.iter().position(wanted))
            .expect("matching row")
    }

    #[test]
    fn the_repository_plan_orders_every_prerequisite_first() {
        let summary = verify(&repository()).expect("repository plan");
        let (plan, _) = baseline();
        let work = plan["work_packages"].as_array().expect("work");
        assert_eq!(summary.order.len(), work.len());
        let at = |id: &str| summary.order.iter().position(|o| o == id).expect("ordered");
        let mut edges = 0;
        for row in work {
            for needed in row["depends_on"].as_array().expect("list") {
                assert!(at(needed.as_str().expect("id")) < at(row["id"].as_str().expect("id")));
                edges += 1;
            }
        }
        assert!(edges > 0);
        assert!(summary.archives > 0 && summary.sources >= summary.archives);
    }

    #[test]
    fn every_archive_needs_exactly_one_mapping_and_extras_need_evidence() {
        let mapped = |s: &Value| !s["catalog_id"].is_null();
        assert!(refusal(|plan| {
            let at = first(plan, "sources", mapped);
            plan["sources"].as_array_mut().expect("list").remove(at);
        })
        .contains("exactly one"));
        assert!(refusal(|plan| {
            let at = first(plan, "sources", mapped);
            let mut again = plan["sources"][at].clone();
            again["id"] = json!("duplicate-archive");
            plan["sources"].as_array_mut().expect("list").push(again);
        })
        .contains("exactly one"));
        assert!(refusal(|plan| {
            let at = first(plan, "sources", |s| s["catalog_id"].is_null());
            plan["sources"][at]["evidence"] = json!([]);
        })
        .contains("needs evidence"));
        assert!(refusal(|plan| {
            let at = first(plan, "sources", mapped);
            plan["sources"][at]["catalog_id"] = json!("no-such-archive");
        })
        .contains("Unknown catalog ID: no-such-archive"));
    }

    #[test]
    fn dependencies_must_be_known_and_acyclic() {
        let depends =
            |on: &str| refusal(|plan| plan["work_packages"][0]["depends_on"] = json!([on]));
        assert!(depends("w04").contains("cycle"));
        assert!(depends("missing").contains("unknown depends_on: ['missing']"));
        assert!(
            refusal(|plan| plan["work_packages"][0]["done_when"] = json!([" "]))
                .contains("acceptance criteria")
        );
    }

    #[test]
    fn a_game_writing_operation_cannot_skip_its_gates() {
        let writes = |o: &Value| o["writes_game"] == json!(true);
        assert!(refusal(|plan| {
            let at = first(plan, "operations", writes);
            plan["operations"][at]["gate"] = json!("w01");
        })
        .contains("live gate"));
        assert!(refusal(|plan| {
            let at = first(plan, "operations", writes);
            let list = plan["operations"][at]["capabilities"]
                .as_array_mut()
                .expect("list");
            list.retain(|c| c != "target-input");
        })
        .contains("needs target-input"));
        assert!(refusal(|plan| plan["operations"][0]["gate"] = Value::Null)
            .ends_with("unknown gate None"));
        assert!(
            refusal(|plan| plan["operations"][0]["writes_game"] = json!(0))
                .contains("must be boolean")
        );
        assert!(refusal(|plan| plan["operations"][0]["outcome"] = json!(""))
            .contains("outcome criterion"));
    }

    #[test]
    fn unknown_providers_and_repeated_ids_are_refused() {
        assert!(
            refusal(|plan| plan["operations"][0]["providers"] = json!(["unreviewed"]))
                .contains("unknown providers")
        );
        assert!(refusal(|plan| {
            let again = plan["operations"][0].clone();
            plan["operations"].as_array_mut().expect("list").push(again);
        })
        .contains("Duplicate operations ID"));
    }

    #[test]
    fn the_plan_cannot_claim_runtime_readiness() {
        assert!(refusal(|plan| plan["executable"] = json!(true)).contains("non-executable"));
        assert!(
            refusal(|plan| plan["operations"][0]["scheduler_ready"] = json!(true))
                .contains("scheduler readiness")
        );
    }

    #[test]
    fn evidence_paths_cannot_leave_the_checkout() {
        let with = |path: &str| refusal(|plan| plan["capabilities"][0]["existing"] = json!([path]));
        for path in [
            "../external.txt",
            "a\\..\\external.txt",
            "C:/external.txt",
            "/external.txt",
            "\\\\server\\share",
        ] {
            assert!(with(path).contains("repository-relative"), "{path}");
        }
        assert!(with("docs").contains("Missing evidence file"));
        assert!(with("docs/no-such-evidence.md").contains("Missing evidence file"));
        assert!(with("").contains("must be a string"));
    }

    #[test]
    fn single_owner_and_lightweight_defaults_are_required() {
        for (field, value) in [
            ("live_input_owners", json!(2)),
            ("live_input_owners", json!(true)),
            ("analysis_workers", json!(1.0)),
            ("queue_limit_proposed", json!(0)),
            ("queue_limit_proposed", json!(33)),
            ("queue_limit_proposed", json!(true)),
            ("unbounded_repeats", json!(true)),
            ("training_during_live_gameplay", json!(true)),
            ("unknown_outcome", Value::Null),
        ] {
            let shown = value.to_string();
            let why = refusal(|plan| plan["defaults"][field] = value);
            assert!(
                why.contains("default") || why.contains("queue"),
                "{field}={shown}: {why}"
            );
        }
        assert!(refusal(|plan| plan["defaults"] = Value::Null).contains("Missing resource"));
    }
}
