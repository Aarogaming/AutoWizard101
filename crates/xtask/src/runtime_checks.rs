//! The checks that load `maelstrom-core`: game-pack validation and the replay scorecard. They are
//! left out of the gate the commit hooks build (`--no-default-features`), where asking for one fails.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::native_lexicon::{GameLexiconPack, ShadowEcsWorld};
use maelstrom_core::replay_scorecard::{
    score_replay_report_json, ReplayGateStatus, ReplayScorecardThresholds,
};
use maelstrom_core::universal_goal::BuildSpec;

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
    Ok(verified_workspaces)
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
