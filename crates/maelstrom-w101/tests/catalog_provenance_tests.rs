//! Every top-level field of the exported W101 catalogs names its source (`catalog_provenance`),
//! the checked-in JSON matches the Rust defaults it is exported from, and the gardening
//! catalog's legacy plant facts equal the sourced table in
//! `ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json`.

use maelstrom_w101::catalog_provenance::{CatalogProvenance, STATUS_UNVERIFIED};
use maelstrom_w101::fishing_domain::FishingCatalogPack;
use maelstrom_w101::gardening_session_orchestrator::GardeningAndBazaarCatalogPack;
use maelstrom_w101::pet_pavilion_orchestrator::PetAndChestCatalogPack;
use maelstrom_w101::pet_talent_calculator::PetTalentCatalogPack;
use serde_json::Value;
use std::path::PathBuf;

/// Fields that identify the catalog rather than claim anything.
const STRUCTURAL: [&str; 3] = ["schema_version", "workspace_id", "provenance"];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn check(name: &str, value: Value, file: &str) {
    let prov: CatalogProvenance =
        serde_json::from_value(value["provenance"].clone()).expect("provenance block");
    assert_eq!(prov.status, STATUS_UNVERIFIED, "{name}");
    assert_eq!(
        prov.undefined_label(),
        None,
        "{name}: label names an undefined source"
    );
    let obj = value.as_object().expect("catalog object");
    for key in obj.keys().filter(|k| !STRUCTURAL.contains(&k.as_str())) {
        assert!(
            prov.fields.contains_key(key),
            "{name}: field `{key}` has no source label"
        );
    }
    for key in prov.fields.keys() {
        assert!(
            obj.contains_key(key),
            "{name}: label for missing field `{key}`"
        );
    }
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("games/w101").join(file)).expect("read catalog"),
    )
    .expect("parse catalog");
    assert_eq!(
        on_disk, value,
        "{file} is stale: re-export it from the Rust defaults"
    );
}

#[test]
fn w101_catalogs_label_every_field_and_match_their_exports() {
    check(
        "gardening",
        serde_json::to_value(GardeningAndBazaarCatalogPack::w101_default()).unwrap(),
        "gardening_and_bazaar_catalog.json",
    );
    check(
        "fishing",
        serde_json::to_value(FishingCatalogPack::w101_default()).unwrap(),
        "fishing_catalog.json",
    );
    check(
        "pet and chest",
        serde_json::to_value(PetAndChestCatalogPack::w101_default()).unwrap(),
        "pet_and_chest_catalog.json",
    );
    check(
        "pet talents",
        serde_json::to_value(PetTalentCatalogPack::w101_default()).unwrap(),
        "pet_talents.json",
    );
}

#[test]
fn gardening_catalog_plant_facts_equal_the_sourced_table() {
    let facts: Value =
        serde_json::from_str(
            &std::fs::read_to_string(repo_root().join(
                "ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json",
            ))
            .expect("read plant-facts.json"),
        )
        .expect("parse plant-facts.json");
    let plants = facts["plants"].as_object().expect("plants");
    let pack = GardeningAndBazaarCatalogPack::w101_default();
    assert_eq!(pack.legacy_plant_facts.len(), plants.len());
    for p in &pack.legacy_plant_facts {
        let f = &plants[&p.name];
        assert_eq!(
            f["stage_hours"]["seedling"]["value"].as_f64(),
            Some(p.seedling_hours)
        );
        assert_eq!(
            f["stage_hours"]["young"]["value"].as_f64(),
            Some(p.young_hours)
        );
        assert_eq!(
            f["stage_hours"]["mature"]["value"].as_f64(),
            Some(p.mature_hours)
        );
        let likes = f["likes"].as_object().expect("likes");
        assert_eq!(likes.len(), p.likes.len());
        for (k, v) in &p.likes {
            assert_eq!(likes[k]["value"].as_f64(), Some(*v), "like {k}");
        }
        let order: Vec<&str> = f["care_order"]["value"]
            .as_array()
            .expect("care order")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(order, p.legacy_care_order);
        assert_eq!(f["need_to_spell"]["value"], "unknown");
        assert_eq!(p.need_to_spell_status, "unknown");
    }
}
