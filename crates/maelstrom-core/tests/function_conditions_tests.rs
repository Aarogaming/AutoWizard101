//! Slot 8: a pack's key primitives become tag preconditions and effects on the manifest
//! function that presses the same key; an unmapped flag keeps the press inadmissible.

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::function_conditions::{decode_conditions, virtual_key, ConditionMountSpec};
use maelstrom_core::ladder_logic::LadderContact;
use maelstrom_core::native_lexicon::GameLexiconPack;

fn read(slug: &str, file: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
        .join(file);
    std::fs::read_to_string(p).expect("pack file")
}

fn w101_manifest() -> AdapterManifest {
    serde_json::from_str(&read("w101", "manifest.json")).expect("manifest")
}

#[test]
fn w101_primitives_bind_to_functions_and_stay_inadmissible_until_states_are_read() {
    let pack = GameLexiconPack::from_json(&read("w101", "lexicon.json")).expect("pack");
    let spec = &pack.condition_mounts[0];
    let doc: serde_json::Value = serde_json::from_str(&read("w101", &spec.source)).expect("json");
    let all = decode_conditions(spec, &doc, &w101_manifest()).expect("decode");
    assert_eq!(all.len(), 5);

    let interact = all
        .iter()
        .find(|f| f.primitive_id == "w101.interact")
        .expect("interact");
    assert_eq!(interact.function.as_deref(), Some("Interact"));
    assert_eq!(
        interact.preconditions,
        [LadderContact::Xic {
            tag: "/ui/prompts/interact#obs.ui.prompt_text.present".into()
        }]
    );
    assert_eq!(
        interact.effects,
        ["/ui/prompts/interact#obs.ui.prompt_text.present"]
    );
    // loading, menu and dialogue have no reader yet, so the press is never cleared.
    let mut unmapped = interact.unmapped.clone();
    unmapped.sort();
    assert_eq!(unmapped, ["dialogue", "loading", "menu"]);
    let showing = BTreeMap::from([(
        "/ui/prompts/interact#obs.ui.prompt_text.present".to_string(),
        1.0,
    )]);
    assert!(!interact.cleared(&showing));

    let escape = all
        .iter()
        .find(|f| f.primitive_id == "w101.escape")
        .expect("escape");
    assert_eq!(escape.function.as_deref(), Some("DismissModal"));
    // Keys the manifest does not declare stay knowledge only.
    let home = all
        .iter()
        .find(|f| f.primitive_id == "w101.go-home")
        .expect("home");
    assert_eq!(home.function, None);
}

fn spec(flags: &str) -> ConditionMountSpec {
    serde_json::from_str(&format!(
        r#"{{ "mount_id": "t", "source": "p.json", "records": "/p", "flags": {flags}, "status": "Candidate" }}"#
    ))
    .expect("spec")
}

#[test]
fn a_fully_mapped_primitive_is_cleared_only_when_every_contact_passes() {
    let s = spec(
        r#"{ "menu": "/ui/m#obs.ui.modal_open", "prompt": "/ui/p#obs.ui.prompt_text.present" }"#,
    );
    let doc = serde_json::json!({ "p": [
        { "id": "x", "key": "X", "requires": { "menu": false, "prompt": true }, "expectChanged": ["prompt", "nobody"] }
    ]});
    let f = &decode_conditions(&s, &doc, &w101_manifest()).expect("decode")[0];
    assert!(f.admissible());
    assert_eq!(f.effects, ["/ui/p#obs.ui.prompt_text.present"]);
    let tags = |menu: Option<f64>, prompt: Option<f64>| {
        let mut t = BTreeMap::new();
        if let Some(v) = menu {
            t.insert("/ui/m#obs.ui.modal_open".to_string(), v);
        }
        if let Some(v) = prompt {
            t.insert("/ui/p#obs.ui.prompt_text.present".to_string(), v);
        }
        t
    };
    assert!(f.cleared(&tags(Some(0.0), Some(1.0))));
    assert!(!f.cleared(&tags(Some(1.0), Some(1.0))), "menu open");
    assert!(!f.cleared(&tags(None, Some(1.0))), "menu unread");
    assert!(!f.cleared(&tags(Some(0.0), None)), "no prompt");
}

#[test]
fn malformed_condition_mounts_and_key_names() {
    let doc = serde_json::json!({ "p": [{ "id": "x", "key": "X", "requires": { "menu": "no" } }] });
    let s = spec(r#"{ "menu": "/ui/m#obs.ui.modal_open" }"#);
    assert!(decode_conditions(&s, &doc, &w101_manifest())
        .unwrap_err()
        .contains("not a bool"));
    assert!(spec(r#"{ "menu": "obs.ui.modal_open" }"#)
        .validate()
        .is_err());
    let no_id = serde_json::json!({ "p": [{ "key": "X" }] });
    assert!(decode_conditions(&s, &no_id, &w101_manifest()).is_err());
    assert_eq!(virtual_key("escape"), Some(0x1B));
    assert_eq!(virtual_key("x"), Some(0x58));
    assert_eq!(virtual_key("F12"), Some(0x7B));
    assert_eq!(virtual_key("F13"), None);
    assert_eq!(virtual_key("MOUSE4"), None);
}
