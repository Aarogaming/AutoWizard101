//! Offline consistency review of saved native combat receipts (`combat-turn.json`).
//!
//! It checks that what a turn claims is carried by the observations stored beside it: an advanced
//! round needs a released input and the next planning snapshot of the same encounter, and a verified
//! action needs an observation of it taken after a released input. It only reads, stops at the first
//! defect, and grants no live action authority.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.combat.receipt-audit",
        inputs: &["combat-receipts"],
        outputs: &["audit-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::routine_replay::sha256_hex;

/// Largest receipt or observation read.
const MAX_JSON_BYTES: u64 = 1_000_000;
/// The turn receipt this audit understands.
const TURN_SCHEMA: u64 = 2;
/// `W101CombatPhase.Planning` in native schema version 2.
const PLANNING_PHASE: u64 = 2;
/// File name of a turn receipt; case is ignored, as Windows file names do.
const TURN_FILE: &str = "combat-turn.json";
/// Report scope line.
const SCOPE: &str = "Offline receipt consistency review. Grants no live action authority.";

/// What one turn receipt supports.
#[derive(Debug, Clone, Serialize)]
pub struct TurnAudit {
    /// Resolved receipt path, with forward slashes.
    pub receipt: String,
    /// SHA-256 of the receipt bytes.
    pub sha256: String,
    /// Observations the receipt names.
    pub observations: usize,
    /// Inputs both accepted and released.
    pub accepted_and_released_inputs: usize,
    /// Observations that saw an action.
    pub action_observations: usize,
    /// The receipt's round advance, with its evidence checked.
    pub round_advanced: bool,
    /// The receipt's verified action, with its evidence checked.
    pub action_verified: bool,
    /// Why the turn ended.
    pub reason: String,
}

/// Totals over every audited turn.
#[derive(Debug, Clone, Serialize)]
pub struct AuditSummary {
    /// Receipts audited.
    pub turns: usize,
    /// Observations across them.
    pub observations: usize,
    /// Turns with at least one released input.
    pub turns_with_released_input: usize,
    /// Turns whose round advanced.
    pub advanced_rounds: usize,
    /// Turns with a verified action.
    pub verified_actions: usize,
    /// How many turns ended for each reason.
    pub reasons: BTreeMap<String, usize>,
}

/// The whole report.
#[derive(Debug, Clone, Serialize)]
pub struct AuditReport {
    /// Report format.
    pub schema_version: u32,
    /// What the report does and does not establish.
    pub scope: &'static str,
    /// Totals.
    pub summary: AuditSummary,
    /// One entry per receipt, in path order.
    pub turns: Vec<TurnAudit>,
}

/// A path as an operator reads it: no Windows `\\?\` prefix, forward slashes.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    };
    text.replace('\\', "/")
}

fn read_json(path: &Path) -> Result<(Value, String), String> {
    let at = |why: String| format!("{}: {why}", shown(path));
    let mut raw = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_JSON_BYTES + 1).read_to_end(&mut raw))
        .map_err(|e| at(e.to_string()))?;
    if raw.len() as u64 > MAX_JSON_BYTES {
        return Err(format!("Receipt exceeds the size limit: {}", shown(path)));
    }
    let value = serde_json::from_slice(&raw).map_err(|e| at(e.to_string()))?;
    Ok((value, sha256_hex(&raw)))
}

/// A required member; its absence is a defect, not a default.
fn member<'a>(value: &'a Value, name: &str, path: &Path) -> Result<&'a Value, String> {
    value
        .get(name)
        .ok_or_else(|| format!("{}: missing {name}", shown(path)))
}

/// Audits one turn receipt. `path` must already be resolved.
fn audit_turn(path: &Path) -> Result<TurnAudit, String> {
    let (turn, digest) = read_json(path)?;
    if member(&turn, "schemaVersion", path)?.as_u64() != Some(TURN_SCHEMA) {
        return Err(format!("Unsupported turn receipt version: {}", shown(path)));
    }
    let folder = path
        .parent()
        .ok_or_else(|| format!("{}: no folder", shown(path)))?;
    let events = member(&turn, "events", path)?
        .as_array()
        .ok_or_else(|| format!("{}: events must be a list", shown(path)))?;

    let mut observations: Vec<Value> = Vec::new();
    let mut ids = BTreeSet::new();
    let mut after_release: Vec<Value> = Vec::new();
    let mut released = 0usize;
    for event in events {
        match member(event, "kind", path)?.as_str() {
            Some("observation") => {
                let file = member(event, "file", path)?
                    .as_str()
                    .ok_or_else(|| format!("{}: file must be a name", shown(path)))?;
                let source = fs::canonicalize(folder.join(file))
                    .map_err(|e| format!("{}: observation {file}: {e}", shown(path)))?;
                if source.parent() != Some(folder) {
                    return Err(format!("Observation must be stored beside {}", shown(path)));
                }
                let (observation, _) = read_json(&source)?;
                if ["Id", "Phase", "Round"]
                    .iter()
                    .any(|key| observation.get(key) != event.get(key))
                {
                    return Err(format!(
                        "Receipt and observation disagree: {}",
                        shown(&source)
                    ));
                }
                let fresh = observation["Id"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty() && ids.insert(id.to_string()));
                if !fresh {
                    return Err(format!(
                        "Duplicate or missing observation ID: {}",
                        shown(&source)
                    ));
                }
                if released > 0 && !observation["ActionObserved"].is_null() {
                    after_release.push(observation["ActionObserved"].clone());
                }
                observations.push(observation);
            }
            Some("input-receipt") => {
                let receipt = member(event, "receipt", path)?;
                if *member(receipt, "Accepted", path)? == Value::Bool(true)
                    && *member(receipt, "InputReleased", path)? == Value::Bool(true)
                {
                    released += 1;
                }
            }
            _ => {}
        }
    }

    let action_verified = *member(&turn, "actionVerified", path)? == Value::Bool(true);
    if action_verified && !after_release.contains(&turn["verifiedAction"]) {
        return Err(format!(
            "Verified action is missing its input or observation: {}",
            shown(path)
        ));
    }
    let round_advanced = *member(&turn, "roundAdvanced", path)? == Value::Bool(true);
    if round_advanced {
        let opening_id = member(&turn, "openingSnapshotId", path)?;
        let opening = observations.iter().find(|o| o["Id"] == *opening_id);
        let followed = opening.is_some_and(|opening| {
            opening["Round"].as_u64().is_some_and(|round| {
                observations.iter().any(|o| {
                    o["Phase"].as_u64() == Some(PLANNING_PHASE)
                        && o["Round"].as_u64() == round.checked_add(1)
                        && o.get("EncounterId") == opening.get("EncounterId")
                })
            })
        });
        if released == 0 || !followed {
            return Err(format!(
                "Round advance is missing consecutive planning evidence: {}",
                shown(path)
            ));
        }
    }
    Ok(TurnAudit {
        receipt: shown(path),
        sha256: digest,
        observations: observations.len(),
        accepted_and_released_inputs: released,
        action_observations: observations
            .iter()
            .filter(|o| !o["ActionObserved"].is_null())
            .count(),
        round_advanced,
        action_verified,
        reason: member(&turn, "reason", path)?
            .as_str()
            .ok_or_else(|| format!("{}: reason must be text", shown(path)))?
            .to_string(),
    })
}

/// Resolved turn receipts below `folder`. Directory links are not followed.
fn discover(folder: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let at = |path: &Path, e: std::io::Error| format!("{}: {e}", shown(path));
    let root = fs::canonicalize(folder).map_err(|e| at(folder, e))?;
    let mut found = BTreeSet::new();
    let mut pending = vec![root.clone()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current).map_err(|e| at(&current, e))? {
            let entry = entry.map_err(|e| at(&current, e))?;
            let path = entry.path();
            if entry.file_type().map_err(|e| at(&path, e))?.is_dir() {
                pending.push(path);
            } else if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(TURN_FILE)
            {
                let resolved = fs::canonicalize(&path).map_err(|e| at(&path, e))?;
                if !resolved.starts_with(&root) {
                    return Err(format!("A turn receipt points outside {}", shown(folder)));
                }
                found.insert(resolved);
            }
        }
    }
    if found.is_empty() {
        return Err(format!("No {TURN_FILE} receipts under {}", shown(folder)));
    }
    Ok(found)
}

/// Audits every turn receipt below `folders`.
pub fn audit_runs(folders: &[PathBuf]) -> Result<AuditReport, String> {
    let mut paths = BTreeSet::new();
    for folder in folders {
        for path in discover(folder)? {
            if !paths.insert(path) {
                return Err(format!(
                    "Overlapping turn receipt folders: {}",
                    shown(folder)
                ));
            }
        }
    }
    let mut ordered: Vec<PathBuf> = paths.into_iter().collect();
    // Component by component without case, the order Windows paths compare in.
    ordered.sort_by_cached_key(|path| {
        path.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    });
    let turns = ordered
        .iter()
        .map(|path| audit_turn(path))
        .collect::<Result<Vec<_>, _>>()?;
    let mut reasons = BTreeMap::new();
    for turn in &turns {
        *reasons.entry(turn.reason.clone()).or_insert(0) += 1;
    }
    Ok(AuditReport {
        schema_version: 1,
        scope: SCOPE,
        summary: AuditSummary {
            turns: turns.len(),
            observations: turns.iter().map(|t| t.observations).sum(),
            turns_with_released_input: turns
                .iter()
                .filter(|t| t.accepted_and_released_inputs > 0)
                .count(),
            advanced_rounds: turns.iter().filter(|t| t.round_advanced).count(),
            verified_actions: turns.iter().filter(|t| t.action_verified).count(),
            reasons,
        },
        turns,
    })
}

/// Parses `<folder>... --output <new.json>`, audits, and writes a report that must not yet exist.
pub fn run(args: &[String]) -> Result<(), String> {
    let (mut folders, mut output) = (Vec::new(), None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--output" if output.is_none() => {
                output = Some(PathBuf::from(rest.next().ok_or("--output needs a path")?));
            }
            flag if flag.starts_with('-') => return Err(format!("unexpected argument '{flag}'")),
            folder => folders.push(PathBuf::from(folder)),
        }
    }
    let (Some(output), false) = (output, folders.is_empty()) else {
        return Err(String::from(
            "usage: maelstrom-combat-audit <run folder>... --output <new report.json>",
        ));
    };
    let report = audit_runs(&folders)?;
    let mut text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::File::options()
        .write(true)
        .create_new(true)
        .open(&output)
        .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()))
        .map_err(|e| format!("{}: {e}", shown(&output)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Folder(PathBuf);

    impl Folder {
        /// A turn whose round advanced from 4 to `second_round`.
        fn new(label: &str, verified: bool, action: Value, second_round: u64) -> Self {
            let path =
                std::env::temp_dir().join(format!("combat-audit-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("mkdir");
            let folder = Self(path);
            folder.write(
                "combat-observation-000.json",
                &json!({"Id": "opening", "Phase": 2, "Round": 4, "EncounterId": "duel"}),
            );
            folder.write(
                "combat-observation-001.json",
                &json!({"Id": "fresh", "Phase": 2, "Round": second_round,
                        "EncounterId": "duel", "ActionObserved": action}),
            );
            folder.write(
                TURN_FILE,
                &json!({
                    "schemaVersion": 2, "openingSnapshotId": "opening", "roundAdvanced": true,
                    "actionVerified": verified, "verifiedAction": action, "reason": "done",
                    "events": [
                        {"kind": "observation", "Id": "opening", "Phase": 2, "Round": 4,
                         "file": "combat-observation-000.json"},
                        {"kind": "input-receipt",
                         "receipt": {"Accepted": true, "InputReleased": true}},
                        {"kind": "observation", "Id": "fresh", "Phase": 2, "Round": 5,
                         "file": "combat-observation-001.json"}
                    ]
                }),
            );
            folder
        }

        fn write(&self, name: &str, value: &Value) {
            fs::write(self.0.join(name), value.to_string()).expect("write");
        }

        fn change(&self, edit: impl FnOnce(&mut Value)) {
            let path = self.0.join(TURN_FILE);
            let mut turn: Value =
                serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
            edit(&mut turn);
            self.write(TURN_FILE, &turn);
        }

        fn audit(&self) -> Result<AuditReport, String> {
            audit_runs(std::slice::from_ref(&self.0))
        }

        fn refusal(&self) -> String {
            self.audit().expect_err("must be refused")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_advanced_round_is_not_a_verified_action() {
        let folder = Folder::new("advance", false, Value::Null, 5);
        let summary = folder.audit().expect("audit").summary;
        assert_eq!(summary.advanced_rounds, 1);
        assert_eq!(summary.turns_with_released_input, 1);
        assert_eq!(summary.verified_actions, 0);
        assert_eq!(summary.reasons["done"], 1);
    }

    #[test]
    fn a_verified_action_needs_its_observation_after_a_released_input() {
        let action = json!({"Round": 4, "ActorSubjectId": "player", "Outcome": 0});
        let folder = Folder::new("verified", true, action, 5);
        assert_eq!(folder.audit().expect("audit").summary.verified_actions, 1);
        folder.change(|turn| turn["events"][1]["receipt"]["InputReleased"] = json!(false));
        assert!(folder
            .refusal()
            .contains("missing its input or observation"));

        let unseen = Folder::new("unseen", true, Value::Null, 5);
        assert!(unseen
            .refusal()
            .contains("missing its input or observation"));
    }

    #[test]
    fn receipts_must_agree_with_the_observations_beside_them() {
        let folder = Folder::new("disagree", false, Value::Null, 6);
        assert!(folder.refusal().contains("observation disagree"));

        let folder = Folder::new("short", false, Value::Null, 5);
        folder.change(|turn| {
            turn["events"].as_array_mut().expect("events").pop();
        });
        assert!(folder.refusal().contains("consecutive planning evidence"));
        folder.change(|turn| {
            let first = turn["events"][0].clone();
            turn["events"].as_array_mut().expect("events").push(first);
        });
        assert!(folder
            .refusal()
            .contains("Duplicate or missing observation ID"));
        folder.change(|turn| turn["events"][0]["file"] = json!("../outside.json"));
        fs::write(folder.0.join("../outside.json"), "{}").expect("write outside");
        let why = folder.refusal();
        let _ = fs::remove_file(folder.0.join("../outside.json"));
        assert!(why.contains("stored beside"), "{why}");
        folder.change(|turn| turn["schemaVersion"] = json!(3));
        assert!(folder
            .refusal()
            .contains("Unsupported turn receipt version"));
    }

    #[test]
    fn folders_must_hold_receipts_once_and_reports_are_never_overwritten() {
        let folder = Folder::new("run", false, Value::Null, 5);
        let twice = [folder.0.clone(), folder.0.clone()];
        assert!(audit_runs(&twice).is_err_and(|e| e.contains("Overlapping")));
        let empty = folder.0.join("empty");
        fs::create_dir(&empty).expect("mkdir");
        assert!(audit_runs(&[empty]).is_err_and(|e| e.contains("No combat-turn.json")));

        let report = folder.0.join("report.json");
        let args = [
            folder.0.display().to_string(),
            String::from("--output"),
            report.display().to_string(),
        ];
        run(&args).expect("first write");
        assert!(run(&args).is_err());
        assert!(run(&args[..1]).is_err());
    }
}
