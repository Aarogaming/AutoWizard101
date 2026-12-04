#![forbid(unsafe_code)]
//! `xtask`: Pure-Rust repository verification & governance CLI (`PROP-RUST-ECOSYSTEM-01`, Phase O4.1).
//!
//! Subcommands:
//! - `cargo xtask verify-packs`: Validates `games/*/manifest.json`, `build-specs.json`, and `hud-calib.json`.
//! - `cargo xtask verify-board`: Validates `docs/coordination/workstreams.json` and `claims.json`.
//! - `cargo xtask verify-ffi-abi`: Verifies `MaelstromRustBridge.cs` `[DllImport]` parity with `crates/maelstrom-ffi/src/lib.rs`.
//! - `cargo xtask scorecard`: Evaluates `tools/fixtures/replay_scorecard_baseline.json`.
//! - `cargo xtask verify-glassbox [--root <dir>] [--baseline <file>] [--exact-baseline]`: The
//!   GlassBox gate, see [`glassbox`].
//! - `cargo xtask update-glassbox-baseline [--root <dir>] [--baseline <file>] [--allow-increase]`:
//!   Rewrites its baseline; raising it needs the owner's `--allow-increase`.
//! - `cargo xtask verify-docs`: Documentation ratchet against `crates/xtask/doc_baseline.json`.
//! - `cargo xtask update-doc-baseline [root]`: Lowers that baseline; never raises it.
//! - `cargo xtask verify-encoding [--quiet]`: Tracked text files are UTF-8 without mojibake.
//! - `cargo xtask verify-response [--strict]`: Marked Markdown follows the 5W1H+BDA layout.
//! - `cargo xtask check`: Runs all eight checks.

mod doc_ratchet;
mod glassbox;
mod text_checks;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::replay_scorecard::{
    score_replay_report_json, ReplayGateStatus, ReplayScorecardThresholds,
};
use maelstrom_core::universal_goal::BuildSpec;

use glassbox::verify_glassbox_baseline;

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
    let entries =
        fs::read_dir(&games_dir).map_err(|e| format!("read {}: {e}", games_dir.display()))?;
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

        let hud_calib_path = ws.join("hud-calib.json");
        if hud_calib_path.exists() {
            let calib_raw = fs::read_to_string(&hud_calib_path)
                .map_err(|e| format!("read {}: {e}", hud_calib_path.display()))?;
            let calib_val: serde_json::Value = serde_json::from_str(&calib_raw)
                .map_err(|e| format!("parse {}: {e}", hud_calib_path.display()))?;
            let Some(hud_obj) = calib_val.get("hud").and_then(|v| v.as_object()) else {
                return Err(format!(
                    "games/{slug}/hud-calib.json missing 'hud' object map"
                ));
            };
            if hud_obj.is_empty() {
                return Err(format!(
                    "games/{slug}/hud-calib.json has empty 'hud' object map"
                ));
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
    let board_path = root
        .join("docs")
        .join("coordination")
        .join("workstreams.json");
    let raw = fs::read_to_string(&board_path)
        .map_err(|e| format!("read {}: {e}", board_path.display()))?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse workstreams.json: {e}"))?;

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

    // Validate claims.json when present: unique task_ids, valid workstream_ids, and
    // non-empty release_note on released claims.
    let claims_path = root.join("docs").join("coordination").join("claims.json");
    if claims_path.exists() {
        let claims_raw = fs::read_to_string(&claims_path)
            .map_err(|e| format!("read {}: {e}", claims_path.display()))?;
        let claims_val: serde_json::Value =
            serde_json::from_str(&claims_raw).map_err(|e| format!("parse claims.json: {e}"))?;
        let claims = claims_val
            .get("claims")
            .and_then(|v| v.as_array())
            .ok_or_else(|| String::from("claims.json missing claims array"))?;
        let mut seen_tasks = BTreeSet::new();
        for claim in claims {
            let task_id = claim
                .get("task_id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| String::from("claim missing non-empty task_id"))?;
            if !seen_tasks.insert(task_id.to_string()) {
                return Err(format!("duplicate claim task_id '{task_id}'"));
            }
            let ws_id = claim
                .get("workstream_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("claim '{task_id}' missing workstream_id"))?;
            if !seen_ids.contains(ws_id) {
                return Err(format!(
                    "claim '{task_id}' references unknown workstream_id '{ws_id}'"
                ));
            }
            let state = claim
                .get("state")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("claim '{task_id}' missing state"))?;
            if state == "released" {
                let note = claim
                    .get("release_note")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if note.trim().is_empty() {
                    return Err(format!(
                        "released claim '{task_id}' missing non-empty release_note"
                    ));
                }
            }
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
    // A missing bridge fails here: retiring the C# bridge has to retire this check with it.
    let cs_raw =
        fs::read_to_string(&cs_path).map_err(|e| format!("read {}: {e}", cs_path.display()))?;
    let ffi_raw =
        fs::read_to_string(&ffi_path).map_err(|e| format!("read {}: {e}", ffi_path.display()))?;

    let mut exports = BTreeSet::new();
    for line in ffi_raw
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
    {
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
        if line.trim_start().starts_with("//") || !line.contains("[DllImport(") {
            continue;
        }
        // The declaration may share the attribute's line or follow within a few lines.
        let symbol = lines
            .iter()
            .skip(i)
            .take(7)
            .find_map(|candidate| candidate.split_once("static extern "))
            .and_then(|(_, declaration)| declaration.split_once('('))
            .and_then(|(before, _)| before.split_whitespace().last())
            .ok_or_else(|| {
                format!(
                    "FFI ABI check cannot read the DllImport at C# line {}",
                    i + 1
                )
            })?;
        checked += 1;
        if !exports.contains(symbol) {
            return Err(format!(
                "FFI ABI parity failed: C# DllImport '{symbol}' missing in crates/maelstrom-ffi/src/lib.rs"
            ));
        }
    }
    if checked == 0 {
        return Err(String::from(
            "FFI ABI check found no DllImport declarations",
        ));
    }
    Ok(checked)
}

pub fn verify_scorecard(root: &Path) -> Result<usize, String> {
    let fixture = root
        .join("tools")
        .join("fixtures")
        .join("replay_scorecard_baseline.json");
    let raw =
        fs::read_to_string(&fixture).map_err(|e| format!("read {}: {e}", fixture.display()))?;
    let res = score_replay_report_json(&raw, ReplayScorecardThresholds::default())?;
    if res.status != ReplayGateStatus::Pass {
        return Err(format!(
            "baseline scorecard held: {}",
            res.reasons.join("; ")
        ));
    }
    Ok(res.observed_cases)
}

fn run_all(root: &Path) -> Result<(), String> {
    let packs = verify_packs(root)?;
    let ws = verify_board(root)?;
    let ffi = verify_ffi_abi(root)?;
    let cases = verify_scorecard(root)?;
    let gb = verify_glassbox_baseline(root)?;
    let docs = doc_ratchet::verify(root)?;
    run_encoding(root, true)?;
    run_response(root, true)?;
    println!(
        "xtask check: PASS (undocumented_pub_types={}, missing_module_header={}, packs={packs}, workstreams={ws}, ffi_imports={ffi}, scorecard_cases={cases}, glassbox_crates={}, unwrap_expect={}, undocumented_unsafe={}, ambient={})",
        docs[0],
        docs[1],
        gb.crate_count,
        gb.total_unwrap_expect,
        gb.total_undocumented_unsafe,
        gb.total_ambient_authority
    );
    Ok(())
}

fn run_encoding(root: &Path, quiet: bool) -> Result<(), String> {
    let report = text_checks::scan_encoding(root, &text_checks::tracked_files(root)?);
    if !quiet {
        for name in &report.excluded {
            println!("excluded (vendored/junk, not rewritten): {name}");
        }
    }
    println!(
        "text-encoding check: {} violation(s), {} excluded file(s)",
        report.violations.len(),
        report.excluded.len()
    );
    if report.violations.is_empty() {
        return Ok(());
    }
    Err(report
        .violations
        .iter()
        .map(|(name, reason)| format!("violation: {}: {reason}", name.escape_default()))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn run_response(root: &Path, strict: bool) -> Result<(), String> {
    let (marked, warnings) = text_checks::check_responses(root)?;
    for warning in &warnings {
        println!("{warning}");
    }
    println!(
        "Response format check: {marked} marked file(s), {} warning(s)",
        warnings.len()
    );
    if strict && !warnings.is_empty() {
        return Err(String::from("response format warnings in strict mode"));
    }
    Ok(())
}

/// True when the subcommand's only argument is `switch`; anything else is refused.
fn only_switch(args: &[String], switch: &str) -> Result<bool, String> {
    match args {
        [] => Ok(false),
        [one] if one == switch => Ok(true),
        other => Err(format!(
            "unknown arguments {other:?} (expected only {switch})"
        )),
    }
}

/// Parses and runs a GlassBox subcommand; an unrecognised argument is refused.
fn run_glassbox(repo: &Path, update: bool, args: &[String]) -> Result<(), String> {
    let switch = if update {
        "--allow-increase"
    } else {
        "--exact-baseline"
    };
    let mut root = repo.to_path_buf();
    let mut baseline = None;
    let mut switched = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || {
            rest.next()
                .map(PathBuf::from)
                .ok_or_else(|| format!("{arg} needs a path"))
        };
        match arg.as_str() {
            "--root" => root = value()?,
            "--baseline" => baseline = Some(value()?),
            other if other == switch => switched = true,
            other => return Err(format!("unknown GlassBox argument '{other}'")),
        }
    }
    let baseline = baseline.unwrap_or_else(|| root.join(glassbox::BASELINE_REL));
    let metadata = |target: &str| glassbox::cargo_metadata(&root, target);
    if update {
        glassbox::update_glassbox_baseline(&root, &baseline, switched, &metadata)?;
        println!("update-glassbox-baseline: wrote {}", baseline.display());
        return Ok(());
    }
    if !root.join("deny.toml").exists() {
        return Err(String::from("missing deny.toml at repo root"));
    }
    let report = glassbox::check_workspace(&root, &baseline, switched, &metadata)
        .map_err(|errors| errors.join("\n"))?;
    for notice in &report.notices {
        println!("glassbox note: {notice} (run update-glassbox-baseline to lock in)");
    }
    println!(
        "verify-glassbox: PASS ({} crates, unwrap_expect={}, undocumented_unsafe={}, ambient={})",
        report.crate_count,
        report.total_unwrap_expect,
        report.total_undocumented_unsafe,
        report.total_ambient_authority
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sub = args.get(1).map(String::as_str).unwrap_or("check");
    let res = repo_root().and_then(|root| match sub {
        "check" => run_all(&root),
        "verify-packs" => verify_packs(&root).map(|n| println!("verify-packs: PASS ({n} packs)")),
        "verify-board" => {
            verify_board(&root).map(|n| println!("verify-board: PASS ({n} workstreams)"))
        }
        "verify-ffi-abi" => {
            verify_ffi_abi(&root).map(|n| println!("verify-ffi-abi: PASS ({n} imports)"))
        }
        "verify-docs" => doc_ratchet::verify(&root).map(|n| {
            println!("verify-docs: PASS (undocumented_pub_types={}, missing_module_header={})", n[0], n[1])
        }),
        "update-doc-baseline" => {
            let target = args.get(2).map_or_else(|| root.clone(), PathBuf::from);
            doc_ratchet::update_baseline(&target)
        }
        "scorecard" => verify_scorecard(&root).map(|n| println!("scorecard: PASS ({n} cases)")),
        "verify-glassbox" => run_glassbox(&root, false, &args[2..]),
        "update-glassbox-baseline" => run_glassbox(&root, true, &args[2..]),
        "verify-encoding" => {
            only_switch(&args[2..], "--quiet").and_then(|quiet| run_encoding(&root, quiet))
        }
        "verify-response" => {
            only_switch(&args[2..], "--strict").and_then(|strict| run_response(&root, strict))
        }
        other => Err(format!(
            "unknown xtask subcommand '{other}' (expected: check | verify-packs | verify-board | verify-ffi-abi | scorecard | verify-glassbox | update-glassbox-baseline | verify-docs | update-doc-baseline | verify-encoding | verify-response)"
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
        let gb = verify_glassbox_baseline(&root).expect("glassbox");
        assert_eq!(gb.crate_count, 9);
        assert_eq!(gb.total_unwrap_expect, 0);
        assert_eq!(gb.total_undocumented_unsafe, 0);
        assert!(gb.total_ambient_authority <= 10);
    }

    #[test]
    fn xtask_board_and_ffi_and_packs_fail_closed_on_injected_defects() {
        let base = std::env::temp_dir().join(format!("xtask-neg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("docs/coordination")).expect("mkdir board");
        fs::create_dir_all(base.join("games/bad")).expect("mkdir games");
        fs::create_dir_all(base.join("crates/maelstrom-ffi/src")).expect("mkdir ffi");
        fs::create_dir_all(base.join("ProjectMaelstrom/ProjectMaelstrom/Utilities"))
            .expect("mkdir cs");

        // 1. Dangling claim workstream_id fails verify_board.
        fs::write(
            base.join("docs/coordination/workstreams.json"),
            r#"{"status_vocabulary":["active"],"workstreams":[{"id":"WS-1","status":"active"}]}"#,
        )
        .expect("write ws");
        fs::write(
            base.join("docs/coordination/claims.json"),
            r#"{"claims":[{"task_id":"T-1","workstream_id":"WS-MISSING","state":"active"}]}"#,
        )
        .expect("write claims");
        assert!(verify_board(&base).is_err());

        // 2. Released claim without release_note fails verify_board.
        fs::write(
            base.join("docs/coordination/claims.json"),
            r#"{"claims":[{"task_id":"T-1","workstream_id":"WS-1","state":"released","release_note":""}]}"#,
        )
        .expect("write claims 2");
        assert!(verify_board(&base).is_err());

        // 3. Missing FFI symbol in lib.rs fails verify_ffi_abi.
        fs::write(
            base.join("crates/maelstrom-ffi/src/lib.rs"),
            "pub extern \"C\" fn maelstrom_ok() {}\n",
        )
        .expect("write ffi");
        fs::write(
            base.join("ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromRustBridge.cs"),
            "[DllImport(\"maelstrom_ffi\")]\nprivate static extern void maelstrom_missing();\n",
        )
        .expect("write cs");
        assert!(verify_ffi_abi(&base).is_err());
        let bridge =
            base.join("ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromRustBridge.cs");
        // Same-line declarations are read, an export in a comment does not count, and a bridge
        // with nothing to check or no bridge at all is a failure.
        fs::write(
            &bridge,
            "[DllImport(\"m\")] static extern void maelstrom_missing();\n",
        )
        .expect("write cs");
        assert!(verify_ffi_abi(&base).is_err());
        fs::write(
            &bridge,
            "[DllImport(\"m\")] static extern void maelstrom_ok();\n",
        )
        .expect("write cs");
        assert_eq!(verify_ffi_abi(&base), Ok(1));
        fs::write(
            base.join("crates/maelstrom-ffi/src/lib.rs"),
            "// pub extern \"C\" fn maelstrom_ok() {}\n",
        )
        .expect("write ffi");
        assert!(verify_ffi_abi(&base).is_err());
        fs::write(&bridge, "class Empty {}\n").expect("write cs");
        assert!(verify_ffi_abi(&base).is_err());
        fs::remove_file(&bridge).expect("remove cs");
        assert!(verify_ffi_abi(&base).is_err());

        // 4. Empty hud-calib.json fails verify_packs.
        fs::write(
            base.join("games/bad/manifest.json"),
            r#"{"schema_version":1,"game_id":"bad","pack_revision":"0.1.0"}"#,
        )
        .expect("write manifest");
        fs::write(base.join("games/bad/hud-calib.json"), r#"{"hud":{}}"#).expect("write calib");
        assert!(verify_packs(&base).is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
