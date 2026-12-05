#![forbid(unsafe_code)]
//! `xtask`: Pure-Rust repository verification & governance CLI (`PROP-RUST-ECOSYSTEM-01`, Phase O4.1).
//!
//! Subcommands:
//! - `cargo xtask verify-packs`: Validates `games/*/manifest.json`, `build-specs.json`, and `hud-calib.json`.
//! - `cargo xtask minecraft-inspect <SAVE_DIR> [--options <PATH>] [--output <JSON>]`:
//!   Tooling-only read of Minecraft save artifacts; no runtime crate, game process or save write.
//! - `cargo xtask verify-board [--root <dir>] [--allow-missing-local] [--strict-claims]`: The
//!   project-board gate, see [`board_checks`].
//! - `cargo xtask verify-claims [--root <dir>] [--strict]`: The claim-evidence gate, see
//!   [`claim_checks`].
//! - `cargo xtask verify-ffi-abi`: Verifies `MaelstromRustBridge.cs` `[DllImport]` parity with `crates/maelstrom-ffi/src/lib.rs`.
//! - `cargo xtask scorecard`: Evaluates `tools/fixtures/replay_scorecard_baseline.json`.
//! - `cargo xtask verify-glassbox [--root <dir>] [--baseline <file>] [--exact-baseline]`: The
//!   GlassBox gate, see [`glassbox`].
//! - `cargo xtask update-glassbox-baseline [--root <dir>] [--baseline <file>] [--allow-increase]`:
//!   Rewrites its baseline; raising it needs the owner's `--allow-increase`.
//! - `cargo xtask verify-docs`: Documentation ratchet against `crates/xtask/doc_baseline.json`.
//! - `cargo xtask update-doc-baseline [root]`: Lowers that baseline; never raises it.
//! - `cargo xtask verify-encoding [--root <dir>] [--quiet]`: Tracked text files are UTF-8 without
//!   mojibake.
//! - `cargo xtask verify-response [--root <dir>] [--strict]`: Marked Markdown follows the 5W1H+BDA
//!   layout.
//! - `cargo xtask verify-capabilities [--root <dir>]`: The capability audit's source references,
//!   see [`capability_checks`].
//! - `cargo xtask verify-integration-map [--root <dir>]`: The Wizard101 integration plan's coverage
//!   and references, see [`integration_map_checks`].
//! - `cargo xtask verify-pack-references [--root <dir>]`: Intent, deck, build-step and dependent-card
//!   references inside the game packs resolve, see [`pack_reference_checks`].
//! - `cargo xtask check`: Runs all twelve checks, the board and claim gates as strictly as the local
//!   gate does, except that uncommitted owned paths are listed instead of failed.
//! - `cargo xtask gate [options]`: The local commit gate, see [`gate`]. The git hooks run it from a
//!   build of the committed `HEAD`.

mod board_checks;
mod capability_checks;
mod claim_checks;
mod doc_ratchet;
mod gate;
mod glassbox;
mod integration_map_checks;
#[cfg(feature = "runtime-checks")]
mod minecraft_inspect;
mod pack_reference_checks;
mod retired;
#[cfg(feature = "runtime-checks")]
mod runtime_checks;
/// Stands in for the checks this build leaves out, so asking for one fails instead of passing.
#[cfg(not(feature = "runtime-checks"))]
mod runtime_checks {
    const ABSENT: &str = "this xtask was built without the runtime checks";

    pub fn verify_packs(_: &std::path::Path) -> Result<usize, String> {
        Err(String::from(ABSENT))
    }

    pub fn verify_scorecard(_: &std::path::Path) -> Result<usize, String> {
        Err(String::from(ABSENT))
    }
}
mod text_checks;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use glassbox::verify_glassbox_baseline;
use runtime_checks::{verify_packs, verify_scorecard};

fn repo_root() -> Result<PathBuf, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .ok_or_else(|| String::from("cannot resolve repo root from CARGO_MANIFEST_DIR"))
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
    // Only a `pub` item is part of the library's surface; this also skips commented-out lines.
    for line in ffi_raw
        .lines()
        .filter(|l| l.trim_start().starts_with("pub "))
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

fn run_all(root: &Path) -> Result<(), String> {
    let packs = verify_packs(root)?;
    let ws = run_board(root, true, true)?;
    run_claims(root, true, true)?;
    let ffi = verify_ffi_abi(root)?;
    let cases = verify_scorecard(root)?;
    let gb = verify_glassbox_baseline(root)?;
    let docs = doc_ratchet::verify(root)?;
    run_encoding(root, true)?;
    run_response(root, true)?;
    let pack_refs = pack_reference_checks::verify(root)?.references;
    let capabilities = capability_checks::verify(root)?;
    let operations = integration_map_checks::verify(root)?.operations;
    println!(
        "xtask check: PASS (capabilities={capabilities}, planned_operations={operations}, pack_references={pack_refs}, undocumented_pub_types={}, missing_module_header={}, packs={packs}, workstreams={ws}, ffi_imports={ffi}, scorecard_cases={cases}, glassbox_crates={}, unwrap_expect={}, undocumented_unsafe={}, ambient={})",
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

/// Runs the board gate and returns the number of workstreams.
fn run_board(root: &Path, allow_missing_local: bool, strict: bool) -> Result<usize, String> {
    let board = root.join(board_checks::DEFAULT_BOARD);
    let report = board_checks::check_board(root, &board, allow_missing_local)
        .map_err(|why| format!("Project board invalid: {why}"))?;
    if !report.errors.is_empty() {
        return Err(format!(
            "Project board invalid: {} issue(s)\n- {}",
            report.errors.len(),
            report.errors.join("\n- ")
        ));
    }
    if !report.warnings.is_empty() {
        let weight = if strict {
            "failing: --strict-claims"
        } else {
            "advisory"
        };
        println!(
            "Claim record warnings: {} ({weight})",
            report.warnings.len()
        );
        for warning in &report.warnings {
            println!("- {warning}");
        }
    }
    if report.fails(strict) {
        return Err(String::from("claim record warnings in strict mode"));
    }
    println!(
        "Project board valid: {} workstreams; evidence paths and dependency graph checked.",
        report.workstreams
    );
    Ok(report.workstreams)
}

/// Runs the claim-evidence gate. With `in_flight`, uncommitted owned paths are listed, not failed.
fn run_claims(root: &Path, strict: bool, in_flight: bool) -> Result<(), String> {
    let mut report = claim_checks::check_claims(root)?;
    if in_flight {
        for violation in report.set_aside_uncommitted() {
            println!("uncommitted work (the commit gate judges its snapshot): {violation}");
        }
    }
    for warning in &report.warnings {
        println!("{warning}");
    }
    if report.registry_skipped {
        println!("Claim evidence check: no claims.json at this root; registry checks skipped.");
    }
    for violation in &report.fresh {
        println!("REGISTRY: {violation}");
    }
    for task in &report.stale {
        println!("BASELINE STALE: {task} no longer violates; delete its baseline line (baseline only shrinks)");
    }
    println!(
        "Claim evidence check: {} warning(s), {} new registry violation(s), {} stale baseline entr(ies)",
        report.warnings.len(),
        report.fresh.len(),
        report.stale.len()
    );
    if report.fails(strict) {
        return Err(String::from("claim evidence check failed"));
    }
    Ok(())
}

/// Parses `[--root <dir>]` and the named switches; anything else is refused.
fn options<const N: usize>(
    repo: &Path,
    args: &[String],
    switches: [&str; N],
) -> Result<(PathBuf, [bool; N]), String> {
    let mut root = repo.to_path_buf();
    let mut set = [false; N];
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--root" {
            root = rest
                .next()
                .map(PathBuf::from)
                .ok_or("--root needs a path")?;
        } else if let Some(at) = switches.iter().position(|switch| arg == switch) {
            set[at] = true;
        } else {
            return Err(format!(
                "unknown argument '{arg}' (expected --root <dir> or one of {switches:?})"
            ));
        }
    }
    Ok((root, set))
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
        #[cfg(feature = "runtime-checks")]
        "minecraft-inspect" => minecraft_inspect::run(&args[1..]),
        "verify-board" => options(&root, &args[2..], ["--allow-missing-local", "--strict-claims"])
            .and_then(|(root, [local, strict])| run_board(&root, local, strict).map(drop)),
        "verify-claims" => options(&root, &args[2..], ["--strict"])
            .and_then(|(root, [strict])| run_claims(&root, strict, false)),
        "verify-ffi-abi" => {
            verify_ffi_abi(&root).map(|n| println!("verify-ffi-abi: PASS ({n} imports)"))
        }
        "verify-capabilities" => options(&root, &args[2..], []).and_then(|(root, [])| {
            capability_checks::verify(&root).map(|n| {
                println!("verify-capabilities: PASS ({n} records; source references only)")
            })
        }),
        "verify-integration-map" => options(&root, &args[2..], []).and_then(|(root, [])| {
            integration_map_checks::verify(&root).map(|found| {
                println!(
                    "Valid plan: {} archives, {} sources, {} capabilities, {} operations.",
                    found.archives, found.sources, found.capabilities, found.operations
                );
                println!("Dependency order: {}", found.order.join(" -> "));
                println!("Planning only: no jobs registered, programs executed or game inputs sent.");
            })
        }),
        "verify-pack-references" => options(&root, &args[2..], []).and_then(|(root, [])| {
            pack_reference_checks::verify(&root).map(|found| {
                for call in &found.unverified {
                    println!("unverified binding: {call}");
                }
                for card in &found.undefined {
                    println!("card defined nowhere: {card}");
                }
                println!(
                    "verify-pack-references: PASS ({} packs, {} references; names only, nothing is run)",
                    found.packs, found.references
                )
            })
        }),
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
        "verify-encoding" => options(&root, &args[2..], ["--quiet"])
            .and_then(|(root, [quiet])| run_encoding(&root, quiet)),
        "verify-response" => options(&root, &args[2..], ["--strict"])
            .and_then(|(root, [strict])| run_response(&root, strict)),
        // ALLOWED_AMBIENT: the system temporary folder is chosen here, at the entry point.
        "gate" => match gate::run(&root, &std::env::temp_dir(), &args[2..]) {
            Ok(true) => Ok(()),
            Ok(false) => Err(String::from("gate failed")),
            Err(why) => Err(why),
        },
        other => Err(format!(
            "unknown xtask subcommand '{other}' (expected: check | verify-packs | verify-board | verify-claims | verify-ffi-abi | verify-capabilities | verify-integration-map | verify-pack-references | scorecard | verify-glassbox | update-glassbox-baseline | verify-docs | update-doc-baseline | verify-encoding | verify-response | gate)"
        )),
    });
    if let Err(err) = res {
        eprintln!("xtask error: {err}");
        std::process::exit(1);
    }
}

#[cfg(all(test, feature = "runtime-checks"))]
mod tests {
    use super::*;

    #[test]
    fn xtask_all_offline_governance_checks_pass_on_repo() {
        let root = repo_root().expect("repo root");
        assert!(verify_packs(&root).expect("packs") >= 3);
        assert!(run_board(&root, true, false).expect("board") >= 20);
        assert!(verify_ffi_abi(&root).expect("ffi") >= 50);
        assert!(verify_scorecard(&root).expect("scorecard") >= 20);
        let gb = verify_glassbox_baseline(&root).expect("glassbox");
        assert_eq!(gb.crate_count, 9);
        assert_eq!(gb.total_unwrap_expect, 0);
        assert_eq!(gb.total_undocumented_unsafe, 0);
        assert!(gb.total_ambient_authority <= 10);
    }

    #[test]
    fn xtask_ffi_and_packs_fail_closed_on_injected_defects() {
        let base = std::env::temp_dir().join(format!("xtask-neg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("games/bad")).expect("mkdir games");
        fs::create_dir_all(base.join("crates/maelstrom-ffi/src")).expect("mkdir ffi");
        fs::create_dir_all(base.join("ProjectMaelstrom/ProjectMaelstrom/Utilities"))
            .expect("mkdir cs");

        // Missing FFI symbol in lib.rs fails verify_ffi_abi.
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
        fs::write(
            base.join("crates/maelstrom-ffi/src/lib.rs"),
            "extern \"C\" fn maelstrom_ok() {}\n",
        )
        .expect("write ffi");
        assert!(verify_ffi_abi(&base).is_err());
        fs::write(&bridge, "class Empty {}\n").expect("write cs");
        assert!(verify_ffi_abi(&base).is_err());
        fs::remove_file(&bridge).expect("remove cs");
        assert!(verify_ffi_abi(&base).is_err());

        // Empty hud-calib.json fails verify_packs.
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
