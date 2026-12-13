//! The checks that load `maelstrom-core`: game-pack validation and the replay scorecard. They are
//! left out of the gate the commit hooks build (`--no-default-features`), where asking for one fails.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use maelstrom_core::activities::ActivityStore;
use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::function_conditions::decode_conditions;
use maelstrom_core::knowledge_tables::KnowledgeStore;
use maelstrom_core::memory_plane::MemoryPlaneProfile;
use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};
use maelstrom_core::policy_tables::policy_tags;
use maelstrom_core::replay_scorecard::{
    score_replay_report_json, ReplayGateStatus, ReplayScorecardThresholds,
};
use maelstrom_core::rung_library;
use maelstrom_core::skeleton_coverage::{apply, audit, CoverageReport, PackListing};
use maelstrom_core::universal_goal::BuildSpec;
use maelstrom_core::universal_name::{NameBook, PackNames};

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

        let lexicon_path = ws.join("lexicon.json");
        if !lexicon_path.exists() {
            return Err(format!(
                "games/{slug}/lexicon.json missing (required for Native Lexicon & Shadow-ECS mapping)"
            ));
        }
        let lexicon_raw = fs::read_to_string(&lexicon_path)
            .map_err(|e| format!("read {}: {e}", lexicon_path.display()))?;
        let lexicon = GameLexiconPack::from_json(&lexicon_raw)
            .map_err(|e| format!("games/{slug}/lexicon.json invalid: {e}"))?;
        lexicon
            .validate_against_manifest(&manifest)
            .map_err(|e| format!("games/{slug}/lexicon.json manifest mismatch: {e}"))?;
        let mut shadow_world = ShadowEcsWorld::from_pack(&lexicon)
            .map_err(|e| format!("games/{slug}/lexicon.json shadow world failed: {e}"))?;
        for (idx, arch_id) in lexicon.archetypes.keys().enumerate() {
            shadow_world
                .spawn_archetype(arch_id, &format!("v{idx}"))
                .map_err(|e| {
                    format!("games/{slug}/lexicon.json archetype '{arch_id}' spawn failed: {e}")
                })?;
        }
        verified_workspaces += 1;
    }

    if verified_workspaces == 0 {
        return Err(String::from("no game packs verified under games/"));
    }
    let open: Vec<String> = skeleton_coverage(root, false)?
        .iter()
        .flat_map(|r| {
            r.open()
                .map(move |g| format!("{}: {}", r.workspace_id, g.key()))
        })
        .collect();
    if !open.is_empty() {
        return Err(format!(
            "pack artifacts with no skeleton mount (mount them or list them in lexicon.json \
             deferred_mounts; `cargo xtask skeleton-coverage` proposes mounts): {}",
            open.join(", ")
        ));
    }
    Ok(verified_workspaces)
}

/// Every pack's skeleton coverage, each audited with all the other packs as donors. With
/// `write`, each pack's proposed mounts are added to its `lexicon.json` (as `Candidate`, for a
/// reviewer to commit); the reports returned are from before the write.
pub fn skeleton_coverage(root: &Path, write: bool) -> Result<Vec<CoverageReport>, String> {
    let games_dir = root.join("games");
    let mut packs = Vec::new();
    for entry in
        fs::read_dir(&games_dir).map_err(|e| format!("read {}: {e}", games_dir.display()))?
    {
        let ws = entry.map_err(|e| format!("dir entry: {e}"))?.path();
        let (manifest_path, lexicon_path) = (ws.join("manifest.json"), ws.join("lexicon.json"));
        if !manifest_path.exists() || !lexicon_path.exists() {
            continue;
        }
        let read =
            |p: &Path| fs::read_to_string(p).map_err(|e| format!("read {}: {e}", p.display()));
        let manifest = AdapterManifest::from_json(&read(&manifest_path)?)
            .map_err(|e| format!("{}: {e:?}", manifest_path.display()))?;
        let lexicon = GameLexiconPack::from_json(&read(&lexicon_path)?)
            .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
        let profile_path = ws.join("memory-bindings.json");
        let profile = if profile_path.exists() {
            Some(
                MemoryPlaneProfile::from_json(&read(&profile_path)?)
                    .map_err(|e| format!("{}: {e}", profile_path.display()))?,
            )
        } else {
            None
        };
        let mut files = Vec::new();
        for file in fs::read_dir(&ws).map_err(|e| format!("read {}: {e}", ws.display()))? {
            let file = file.map_err(|e| format!("dir entry: {e}"))?.path();
            if file.is_file() {
                if let Some(name) = file.file_name().and_then(|n| n.to_str()) {
                    files.push(name.to_string());
                }
            }
        }
        // Every knowledge mount must decode from its file into one store without a clash.
        let mut store = KnowledgeStore::default();
        for k in &lexicon.knowledge_mounts {
            let source = ws.join(&k.source);
            let doc: serde_json::Value = serde_json::from_str(&read(&source)?)
                .map_err(|e| format!("parse {}: {e}", source.display()))?;
            store
                .load(k, &doc)
                .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
        }
        // Every universal name binds to a record a knowledge mount loaded, and no name repeats.
        let names_path = ws.join("names.json");
        if names_path.exists() {
            let names = PackNames::from_json(&read(&names_path)?)
                .map_err(|e| format!("{}: {e}", names_path.display()))?;
            NameBook::build(&names, &store)
                .map_err(|e| format!("{}: {e}", names_path.display()))?;
        }
        // Every activity mount decodes, and no step asks for a capability the manifest lacks.
        let mut activities = ActivityStore::default();
        for a in &lexicon.activity_mounts {
            let source = ws.join(&a.source);
            let doc: serde_json::Value = serde_json::from_str(&read(&source)?)
                .map_err(|e| format!("parse {}: {e}", source.display()))?;
            activities
                .load(a, &doc)
                .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
        }
        // Every condition mount decodes. A primitive whose key no requires_functions entry
        // binds stays knowledge only: declaring it a function would make it dispatchable.
        for c in &lexicon.condition_mounts {
            let source = ws.join(&c.source);
            let doc: serde_json::Value = serde_json::from_str(&read(&source)?)
                .map_err(|e| format!("parse {}: {e}", source.display()))?;
            decode_conditions(c, &doc, &manifest)
                .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
        }
        let mut policy = std::collections::BTreeSet::new();
        // Every policy mount yields thresholds.
        for p in &lexicon.policy_mounts {
            let source = ws.join(&p.source);
            let doc: serde_json::Value = serde_json::from_str(&read(&source)?)
                .map_err(|e| format!("parse {}: {e}", source.display()))?;
            let tags =
                policy_tags(p, &doc).map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
            policy.extend(tags.into_iter().map(|(name, _)| name));
        }
        // Every program the pack declares builds, and the pack supplies all of its inputs.
        let world = ShadowEcsWorld::from_pack(&lexicon)
            .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
        let has_path = |path: &str| world.entity_by_path(path).is_some();
        let mut runs = Vec::new();
        let mut programs = Vec::new();
        let mut unfed = BTreeSet::new();
        for use_ in &lexicon.rung_programs {
            let program = use_
                .build()
                .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
            let unmet = rung_library::unmet_inputs(&program, has_path, &policy);
            unfed.extend(rung_library::unfed_inputs(&program, &lexicon));
            if !unmet.is_empty() {
                return Err(format!(
                    "{}: rung program '{}' {:?} lacks inputs {unmet:?}",
                    lexicon_path.display(),
                    use_.program,
                    use_.params
                ));
            }
            runs.push(format!(
                "{}{:?}",
                use_.program,
                use_.params.values().collect::<Vec<_>>()
            ));
            programs.push(program);
        }
        eprintln!(
            "rung-library: {} runs {runs:?}",
            ws.file_name().and_then(|n| n.to_str()).unwrap_or("?")
        );
        // Every coil those programs energize has a card binding (a function or a reason).
        maelstrom_core::card_router::check_bindings(&programs, &lexicon.card_bindings)
            .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
        eprintln!(
            "rung-library: {} has no live source for {unfed:?}",
            ws.file_name().and_then(|n| n.to_str()).unwrap_or("?")
        );
        let bound = lexicon
            .card_bindings
            .values()
            .filter(|b| b.function.is_some())
            .count();
        eprintln!(
            "card-router: {} binds {bound} of {} coils to functions",
            ws.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
            lexicon.card_bindings.len()
        );
        let unbound = activities.unbound_steps(&manifest);
        if !unbound.is_empty() {
            return Err(format!(
                "{}: activity steps name capabilities the manifest does not declare: {unbound:?}",
                lexicon_path.display()
            ));
        }
        let hud_path = ws.join("hud-calib.json");
        let hud: Option<serde_json::Value> = if hud_path.exists() {
            Some(
                serde_json::from_str(&read(&hud_path)?)
                    .map_err(|e| format!("parse {}: {e}", hud_path.display()))?,
            )
        } else {
            None
        };
        let listing = PackListing::new(files, hud.as_ref());
        packs.push((lexicon_path, manifest, lexicon, profile, listing));
    }
    let donors: Vec<&GameLexiconPack> = packs.iter().map(|(_, _, l, _, _)| l).collect();
    let mut reports = Vec::new();
    for (path, manifest, lexicon, profile, listing) in &packs {
        let report = audit(lexicon, manifest, profile.as_ref(), listing, &donors)?;
        if write && report.open().any(|g| g.proposal.is_some()) {
            let mut filled = lexicon.clone();
            apply(&mut filled, &report)?;
            let text = serde_json::to_string_pretty(&filled).map_err(|e| e.to_string())?;
            fs::write(path, text + "\n").map_err(|e| format!("write {}: {e}", path.display()))?;
        }
        reports.push(report);
    }
    Ok(reports)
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
