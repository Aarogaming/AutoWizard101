#![forbid(unsafe_code)]
//! `xtask`: Pure-Rust repository verification & governance CLI (`PROP-RUST-ECOSYSTEM-01`, Phase O4).
//!
//! Subcommands:
//! - `cargo xtask verify-packs`: Validates `games/*/manifest.json` and `games/*/build-specs.json`.
//! - `cargo xtask verify-board`: Validates `docs/coordination/workstreams.json` schema and statuses.
//! - `cargo xtask verify-ffi-abi`: Verifies `MaelstromRustBridge.cs` `[DllImport]` parity with `crates/maelstrom-ffi/src/lib.rs`.
//! - `cargo xtask scorecard`: Evaluates `tools/fixtures/replay_scorecard_baseline.json`.
//! - `cargo xtask check`: Runs all four checks.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::replay_scorecard::{
    score_replay_report_json, ReplayGateStatus, ReplayScorecardThresholds,
};
use maelstrom_core::universal_goal::BuildSpec;

fn repo_root() -> Result<PathBuf, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .ok_or_else(|| String::from("cannot resolve repo root from CARGO_MANIFEST_DIR"))
}

pub fn verify_packs(root: &Path) -> Result<usize, String> {
    let games_dir = root.join("games");
    let entries = fs::read_dir(&games_dir)
        .map_err(|e| format!("read {}: {e}", games_dir.display()))?;
    let mut verified_workspaces = 0usize;

    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let ws = entry.path();
        if !ws.is_dir() {
            continue;
        }
        let slug = ws
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| String::from("non-utf8 workspace dir"))?;
        let manifest_path = ws.join("manifest.json");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        let manifest = AdapterManifest::from_json(&manifest_raw)
            .map_err(|e| format!("manifest '{slug}' invalid: {e:?}"))?;

        let mut bound_set: BTreeSet<String> = manifest
            .requires_functions
            .keys()
            .chain(manifest.provides_data.keys())
            .cloned()
            .collect();
        bound_set.extend(manifest.skeleton_slots.keys().cloned());
        let bound_caps: Vec<String> = bound_set.into_iter().collect();

        let specs_path = ws.join("build-specs.json");
        if specs_path.exists() {
            let specs_raw = fs::read_to_string(&specs_path)
                .map_err(|e| format!("read {}: {e}", specs_path.display()))?;
            let specs: Vec<BuildSpec> = serde_json::from_str(&specs_raw)
                .map_err(|e| format!("parse {}: {e}", specs_path.display()))?;
            for spec in &specs {
                let rep = spec.validate(&bound_caps);
                if !rep.ok {
                    return Err(format!(
                        "games/{slug}/build-specs.json '{}' invalid: {}",
                        spec.spec_id,
                        rep.errors.join("; ")
                    ));
                }
            }
        }
        verified_workspaces += 1;
    }

    if verified_workspaces == 0 {
        return Err(String::from("no game packs verified under games/"));
    }
    Ok(verified_workspaces)
}

pub fn verify_board(root: &Path) -> Result<usize, String> {
    let board_path = root.join("docs").join("coordination").join("workstreams.json");
    let raw = fs::read_to_string(&board_path)
        .map_err(|e| format!("read {}: {e}", board_path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("parse workstreams.json: {e}"))?;

    let vocab: BTreeSet<&str> = val
        .get("status_vocabulary")
        .and_then(|v| v.as_array())
        .ok_or_else(|| String::from("workstreams.json missing status_vocabulary"))?
        .iter()
        .filter_map(|v| v.as_str())
        .collect();

    let workstreams = val
        .get("workstreams")
        .and_then(|v| v.as_array())
        .ok_or_else(|| String::from("workstreams.json missing workstreams array"))?;

    let mut seen_ids = BTreeSet::new();
    for ws in workstreams {
        let id = ws
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| String::from("workstream missing non-empty id"))?;
        if !seen_ids.insert(id.to_string()) {
            return Err(format!("duplicate workstream id '{id}'"));
        }
        let status = ws
            .get("status")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("workstream '{id}' missing status"))?;
        if !vocab.contains(status) {
            return Err(format!("workstream '{id}' has unknown status '{status}'"));
        }
    }
    Ok(seen_ids.len())
}

pub fn verify_ffi_abi(root: &Path) -> Result<usize, String> {
    let cs_path = root
        .join("ProjectMaelstrom")
        .join("ProjectMaelstrom")
        .join("Utilities")
        .join("MaelstromRustBridge.cs");
    let ffi_path = root
        .join("crates")
        .join("maelstrom-ffi")
        .join("src")
        .join("lib.rs");
    if !cs_path.exists() {
        return Ok(0);
    }

    let cs_raw = fs::read_to_string(&cs_path)
        .map_err(|e| format!("read {}: {e}", cs_path.display()))?;
    let ffi_raw = fs::read_to_string(&ffi_path)
        .map_err(|e| format!("read {}: {e}", ffi_path.display()))?;

    let mut exports = BTreeSet::new();
    for line in ffi_raw.lines() {
        if let Some(idx) = line.find("extern \"C\" fn ") {
            let rest = &line[idx + "extern \"C\" fn ".len()..];
            if let Some(end) = rest.find('(') {
                let sym = rest[..end].trim();
                if !sym.is_empty() {
                    exports.insert(sym.to_string());
                }
            }
        }
    }

    let mut checked = 0usize;
    let lines: Vec<&str> = cs_raw.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.contains("[DllImport(") {
            for candidate in lines.iter().skip(i + 1).take(6) {
                if candidate.contains("static extern ") {
                    if let Some(paren) = candidate.find('(') {
                        let before = candidate[..paren].trim();
                        if let Some(sym) = before.split_whitespace().last() {
                            checked += 1;
                            if !exports.contains(sym) {
                                return Err(format!(
                                    "FFI ABI parity failed: C# DllImport '{sym}' missing in crates/maelstrom-ffi/src/lib.rs"
                                ));
                            }
                        }
                    }
                    break;
                }
            }
        }
    }
    Ok(checked)
}

pub fn verify_scorecard(root: &Path) -> Result<usize, String> {
    let fixture = root
        .join("tools")
        .join("fixtures")
        .join("replay_scorecard_baseline.json");
    let raw = fs::read_to_string(&fixture)
        .map_err(|e| format!("read {}: {e}", fixture.display()))?;
    let res = score_replay_report_json(&raw, ReplayScorecardThresholds::default())?;
    if res.status != ReplayGateStatus::Pass {
        return Err(format!(
            "baseline scorecard held: {}",
            res.reasons.join("; ")
        ));
    }
    Ok(res.observed_cases)
}

pub fn verify_glassbox_baseline(root: &Path) -> Result<usize, String> {
    let deny_path = root.join("deny.toml");
    if !deny_path.exists() {
        return Err(String::from("missing deny.toml at repo root"));
    }
    let baseline_path = root.join("tools").join("glassbox_baseline.json");
    let raw = fs::read_to_string(&baseline_path)
        .map_err(|e| format!("read {}: {e}", baseline_path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("parse glassbox_baseline.json: {e}"))?;
    let crates = val
        .get("crates")
        .and_then(|v| v.as_object())
        .ok_or_else(|| String::from("glassbox_baseline.json missing crates object"))?;
    for (name, entry) in crates {
        let unwrap_expect = entry
            .get("unwrap_expect")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("crate '{name}' missing unwrap_expect"))?;
        let undoc_unsafe = entry
            .get("undocumented_unsafe")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("crate '{name}' missing undocumented_unsafe"))?;
        if unwrap_expect != 0 || undoc_unsafe != 0 {
            return Err(format!(
                "crate '{name}' baseline regression: unwrap_expect={unwrap_expect}, undocumented_unsafe={undoc_unsafe}"
            ));
        }
    }
    Ok(crates.len())
}

fn run_all(root: &Path) -> Result<(), String> {
    let packs = verify_packs(root)?;
    let ws = verify_board(root)?;
    let ffi = verify_ffi_abi(root)?;
    let cases = verify_scorecard(root)?;
    let crates = verify_glassbox_baseline(root)?;
    println!(
        "xtask check: PASS (packs={packs}, workstreams={ws}, ffi_imports={ffi}, scorecard_cases={cases}, glassbox_crates={crates})"
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sub = args.get(1).map(String::as_str).unwrap_or("check");
    let res = repo_root().and_then(|root| match sub {
        "check" => run_all(&root),
        "verify-packs" => verify_packs(&root).map(|n| println!("verify-packs: PASS ({n} packs)")),
        "verify-board" => verify_board(&root).map(|n| println!("verify-board: PASS ({n} workstreams)")),
        "verify-ffi-abi" => verify_ffi_abi(&root).map(|n| println!("verify-ffi-abi: PASS ({n} imports)")),
        "scorecard" => verify_scorecard(&root).map(|n| println!("scorecard: PASS ({n} cases)")),
        "verify-glassbox" => {
            verify_glassbox_baseline(&root).map(|n| println!("verify-glassbox: PASS ({n} crates)"))
        }
        other => Err(format!(
            "unknown xtask subcommand '{other}' (expected: check | verify-packs | verify-board | verify-ffi-abi | scorecard | verify-glassbox)"
        )),
    });
    if let Err(err) = res {
        eprintln!("xtask error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xtask_all_offline_governance_checks_pass_on_repo() {
        let root = repo_root().expect("repo root");
        assert!(verify_packs(&root).expect("packs") >= 3);
        assert!(verify_board(&root).expect("board") >= 20);
        assert!(verify_ffi_abi(&root).expect("ffi") >= 50);
        assert!(verify_scorecard(&root).expect("scorecard") >= 20);
        assert!(verify_glassbox_baseline(&root).expect("glassbox") >= 9);
    }
}
