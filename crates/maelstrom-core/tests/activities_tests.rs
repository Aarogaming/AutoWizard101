//! The `/activities` slot over the shipped packs: W101's kernel activities and Minecraft's
//! phase procedures decode into one neutral record, every step names a declared capability,
//! and malformed activity files are refused.

use maelstrom_core::activities::{decode_activities, ActivityMountSpec, ActivityStore};
use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::maelstrom_vm::{ActivityKernelKind, WrapperAction};
use maelstrom_core::native_lexicon::GameLexiconPack;

fn pack_dir(slug: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
}

fn read(slug: &str, file: &str) -> String {
    std::fs::read_to_string(pack_dir(slug).join(file)).expect("pack file")
}

fn store(slug: &str) -> (ActivityStore, AdapterManifest) {
    let pack = GameLexiconPack::from_json(&read(slug, "lexicon.json")).expect("pack");
    let mut store = ActivityStore::default();
    for a in &pack.activity_mounts {
        let doc: serde_json::Value = serde_json::from_str(&read(slug, &a.source)).expect("json");
        store.load(a, &doc).expect("load");
    }
    let manifest = AdapterManifest::from_json(&read(slug, "manifest.json")).expect("manifest");
    (store, manifest)
}

#[test]
fn w101_kernel_activities_carry_their_fill_ins_and_limits() {
    let (w101, manifest) = store("w101");
    // 17 kernel activities and 2 build specs.
    assert_eq!(w101.len(), 19);
    assert!(w101.unbound_steps(&manifest).is_empty());

    let fishing = w101.get("/activities/w101_fishing").expect("fishing");
    assert_eq!(fishing.kernel, Some(ActivityKernelKind::TimedResourceCycle));
    let wrapper = fishing.wrapper.as_ref().expect("wrapper");
    assert_eq!(wrapper.enter, WrapperAction::TapKey(49));
    let params = fishing.limit_params();
    assert_eq!(params.get("limit.min_resource_cost"), Some(&3.0));
    assert_eq!(params.get("limit.timeout_ms"), Some(&30_000.0));

    // An activity with no watchdog has no timeout fill-in, rather than a made-up one.
    let combat = w101.get("/activities/w101_combat_farm").expect("combat");
    assert!(!combat.limit_params().contains_key("limit.timeout_ms"));
    assert!(combat.limit_params().contains_key("limit.cooldown_ms"));
}

#[test]
fn minecraft_phase_procedures_are_bound_to_declared_capabilities() {
    let (mc, manifest) = store("minecraft");
    // 2 farming procedures, plus build specs and one-step intents.
    assert_eq!(mc.len(), 10);
    let eat = mc.get("/activities/mc_eat_food").expect("intent");
    assert_eq!(eat.steps.len(), 1);
    assert_eq!(eat.steps[0].capability, "Interact");
    assert!(mc.unbound_steps(&manifest).is_empty());
    let harvest = mc.get("/activities/mc_farm_harvest_crop").expect("harvest");
    let caps: Vec<&str> = harvest
        .steps
        .iter()
        .map(|s| s.capability.as_str())
        .collect();
    assert_eq!(caps, ["MoveForward", "Interact", "vital.health_ratio"]);
    assert!(harvest.kernel.is_none() && !harvest.postconditions.is_empty());
    // A procedure states no limits: the card executor's own defaults apply, none invented.
    assert!(harvest.limit_params().is_empty());

    // The deferred step card would ask for a camera turn this manifest cannot press.
    let spec: ActivityMountSpec = serde_json::from_str(
        r#"{ "mount_id": "t", "source": "t.json", "records": "/r", "shape": "phase_recipes", "status": "Candidate" }"#,
    )
    .expect("spec");
    let doc = serde_json::json!({ "r": [ { "id": "place_and_reacquire", "phases": [
        { "verb": "Manipulate", "capability": "Interact" },
        { "verb": "Observe", "capability": "TurnCamera" } ] } ] });
    let mut probe = ActivityStore::default();
    probe.load(&spec, &doc).expect("load");
    assert_eq!(
        probe.unbound_steps(&manifest),
        [("place_and_reacquire".to_string(), "TurnCamera".to_string())]
    );
}

#[test]
fn malformed_activity_files_are_refused() {
    let spec = |shape: &str| -> ActivityMountSpec {
        serde_json::from_str(&format!(
            r#"{{ "mount_id": "t", "source": "t.json", "records": "/r", "shape": "{shape}", "status": "Candidate" }}"#
        ))
        .expect("spec")
    };
    let recipes = spec("phase_recipes");
    let step = serde_json::json!({ "verb": "Navigate", "capability": "MoveForward" });

    let no_steps = serde_json::json!({ "r": [ { "id": "a", "phases": [] } ] });
    assert!(decode_activities(&recipes, &no_steps)
        .unwrap_err()
        .contains("no steps"));
    let no_array = serde_json::json!({ "x": [] });
    assert!(decode_activities(&recipes, &no_array)
        .unwrap_err()
        .contains("no array"));

    let twice = serde_json::json!({ "r": [ { "id": "a", "phases": [step] }, { "id": "a", "phases": [step] } ] });
    let mut s = ActivityStore::default();
    assert!(s.load(&recipes, &twice).unwrap_err().contains("twice"));

    let mut catalog: serde_json::Value =
        serde_json::from_str(&read("w101", "activity_catalog.json")).expect("json");
    catalog["activities"][0]["cooldown_ms"] = serde_json::json!(-1.0);
    let kernels = ActivityMountSpec {
        records: "/activities".into(),
        ..spec("kernel_specs")
    };
    assert!(decode_activities(&kernels, &catalog)
        .unwrap_err()
        .contains("cooldown_ms"));

    let mut bad_name = spec("phase_recipes");
    bad_name.source = "../t.json".into();
    assert!(bad_name.validate().is_err());
}

/// A build spec's phases flatten into steps in order, its phase and acceptance predicates
/// become postconditions, and a spec that fails `BuildSpec::validate` is refused.
#[test]
fn build_specs_flatten_into_steps_and_invalid_specs_are_refused() {
    let (w101, _) = store("w101");
    let garden = w101
        .get("/activities/w101_stacked_garden_69_v1")
        .expect("garden");
    let caps: Vec<&str> = garden.steps.iter().map(|s| s.capability.as_str()).collect();
    assert_eq!(
        caps,
        [
            "vital.energy_ratio",
            "MoveForward",
            "Interact",
            "hud.prompt_text"
        ]
    );
    assert_eq!(
        garden.postconditions,
        [
            "energy_above_45",
            "garden_needs_cleared",
            "garden_needs_cleared"
        ]
    );
    assert!(garden.display_name.is_some() && garden.limit_params().is_empty());

    let spec: ActivityMountSpec = serde_json::from_str(
        r#"{ "mount_id": "t", "source": "t.json", "records": "", "shape": "build_specs", "status": "Candidate" }"#,
    )
    .expect("spec");
    let empty = serde_json::json!([{ "spec_id": "x", "schema_version": 1, "workspace_id": "w",
        "title": "t", "phases": [], "acceptance_predicates": [] }]);
    assert!(decode_activities(&spec, &empty).is_err());
}
