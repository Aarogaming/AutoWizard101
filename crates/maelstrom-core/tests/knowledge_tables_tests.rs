//! Pack fact files mounted under `/knowledge/...`: the shipped W101 and Minecraft tables
//! decode into one store per pack, game-neutral labels answer topology, recipe and affinity
//! questions, and malformed tables are refused.

use maelstrom_core::knowledge_tables::{
    decode_knowledge_table, KnowledgeMountSpec, KnowledgeStore,
};
use maelstrom_core::logical_contract::LogicalValue;
use maelstrom_core::native_lexicon::{GameLexiconPack, NativeLabel};

fn pack_dir(slug: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../games")
        .join(slug)
}

fn store(slug: &str) -> KnowledgeStore {
    let raw = std::fs::read_to_string(pack_dir(slug).join("lexicon.json")).expect("lexicon");
    let pack = GameLexiconPack::from_json(&raw).expect("pack");
    let mut store = KnowledgeStore::default();
    for k in &pack.knowledge_mounts {
        let text = std::fs::read_to_string(pack_dir(slug).join(&k.source)).expect("source");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("json");
        store.load(k, &doc).expect("load");
    }
    store
}

fn label(raw: &str) -> NativeLabel {
    NativeLabel::parse(raw).expect("label")
}

fn text(v: Option<&LogicalValue>) -> Option<&str> {
    match v {
        Some(LogicalValue::Text(s)) => Some(s),
        _ => None,
    }
}

#[test]
fn w101_topology_recipes_and_affinities_decode_under_neutral_labels() {
    let w101 = store("w101");
    assert!(w101.len() > 400, "{} records", w101.len());

    // A link names both ends and its cost; the regions it joins exist.
    let link = w101
        .get("/knowledge/topology/links/COMMONS-RAVENWOOD")
        .expect("link");
    assert_eq!(
        text(link.get(&label("knowledge.rel.links_to"))),
        Some("RAVENWOOD")
    );
    assert_eq!(
        link.get(&label("knowledge.prop.travel_cost")),
        Some(&LogicalValue::Float(8.0))
    );
    for end in ["COMMONS", "RAVENWOOD"] {
        assert!(w101
            .get(&format!("/knowledge/topology/regions/{end}"))
            .is_some());
    }
    // Every link's ends are regions the same pack declares.
    let regions: Vec<&str> = w101
        .under("/knowledge/topology/regions")
        .map(|(p, _)| p.rsplit('/').next().unwrap_or(p))
        .collect();
    let mut links = 0;
    for (path, rec) in w101.under("/knowledge/topology/links") {
        links += 1;
        for rel in ["knowledge.rel.links_from", "knowledge.rel.links_to"] {
            let end = text(rec.get(&label(rel))).expect("end");
            assert!(regions.contains(&end), "{path}: {end} is no region");
        }
    }
    assert!(links > 100);

    // Anchors carry a position vec3 from three fields.
    let (_, anchor) = w101
        .under("/knowledge/topology/anchors")
        .next()
        .expect("anchor");
    assert!(matches!(
        anchor.get(&label("knowledge.prop.position")),
        Some(LogicalValue::Vec3(_))
    ));

    // A recipe lists what it consumes from an array of objects.
    let recipe = w101
        .get("/knowledge/recipes/crafting/transmute_diamond")
        .expect("recipe");
    assert_eq!(
        text(recipe.get(&label("knowledge.rel.consumes"))),
        Some("Ore")
    );
    assert_eq!(
        text(recipe.get(&label("knowledge.rel.produces"))),
        Some("Diamond")
    );

    // The affinity matrix answers attacker x defender.
    let fire = w101
        .get("/knowledge/affinity_matrix/Fire-Fire")
        .expect("affinity");
    assert_eq!(
        fire.get(&label("knowledge.prop.multiplier")),
        Some(&LogicalValue::Float(0.8))
    );
}

#[test]
fn minecraft_recipes_share_the_recipe_path_and_sanitize_ids() {
    let mc = store("minecraft");
    let crafting: Vec<&str> = mc
        .under("/knowledge/recipes/crafting")
        .map(|(p, _)| p)
        .collect();
    assert!(!crafting.is_empty());
    assert!(crafting
        .contains(&"/knowledge/recipes/crafting/minecraft:recipes_decorations_crafting_table"));
    assert!(crafting.iter().all(|p| p.matches('/').count() == 4));
}

fn spec(raw: &str) -> KnowledgeMountSpec {
    serde_json::from_str(raw).expect("spec")
}

#[test]
fn malformed_tables_are_refused() {
    let base = r#"{ "mount_id": "t", "source": "t.json", "records": "/rows", "id_fields": ["id"],
                    "path": "/knowledge/test", "status": "Candidate",
                    "fields": { "v": "knowledge.prop.category" } }"#;
    let ok = spec(base);
    let doc = serde_json::json!({ "rows": [ { "id": "a", "v": "x" }, { "id": "b" } ] });
    let rows = decode_knowledge_table(&ok, &doc).expect("decode");
    assert_eq!(rows.len(), 2);
    assert!(
        rows[1].properties.is_empty(),
        "a missing field is skipped, not invented"
    );

    let dup = serde_json::json!({ "rows": [ { "id": "a" }, { "id": "a" } ] });
    assert!(decode_knowledge_table(&ok, &dup)
        .unwrap_err()
        .contains("share id"));
    let no_id = serde_json::json!({ "rows": [ { "v": "x" } ] });
    assert!(decode_knowledge_table(&ok, &no_id)
        .unwrap_err()
        .contains("id fields"));
    let no_rows = serde_json::json!({ "other": [] });
    assert!(decode_knowledge_table(&ok, &no_rows)
        .unwrap_err()
        .contains("no array"));

    for bad in [
        base.replace("/knowledge/test", "/world/test"),
        base.replace("t.json", "../t.json"),
        base.replace("knowledge.prop.category", "obs.ui.prompt_text"),
        base.replace("\"v\":", "\"a,b\":"),
        // Two expressions writing one label would silently overwrite each other.
        base.replace(
            "\"v\": \"knowledge.prop.category\"",
            "\"v\": \"knowledge.prop.category\", \"w\": \"knowledge.prop.category\"",
        ),
    ] {
        assert!(spec(&bad).validate().is_err(), "{bad}");
    }

    // Two mounts may share a path, never a record.
    let mut store = KnowledgeStore::default();
    store.load(&ok, &doc).expect("first");
    assert!(store
        .load(&ok, &doc)
        .unwrap_err()
        .contains("already loaded"));
}

/// W101 lore keys: a boss's two spell columns hold one relation, so `a+b` joins the present
/// ones and a missing (null) column adds nothing.
#[test]
fn boss_lore_keys_join_both_spell_columns() {
    let w101 = store("w101");
    let drops = label("knowledge.rel.drops_item");
    let zone = label("knowledge.rel.located_in_zone");
    let loremagus = w101
        .get("/knowledge/bosses/lore_keys/High_Loremagus")
        .expect("loremagus");
    assert_eq!(
        text(loremagus.get(&drops)),
        Some("Brimstone Revenant|Luminous Weaver")
    );
    assert_eq!(text(loremagus.get(&zone)), Some("Dragonspyre"));
    let baron = w101
        .get("/knowledge/bosses/lore_keys/Baron_von_Bracken")
        .expect("baron");
    assert_eq!(text(baron.get(&drops)), Some("Pigsie"));
}
