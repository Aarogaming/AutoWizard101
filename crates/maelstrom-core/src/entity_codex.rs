//! `entity_codex`: the game-neutral form of what a game's installed files say about each kind
//! of creature, and how it becomes `ArchetypeBlueprint`s on the lexicon skeleton
//! (`PROP-ASSET-CODEX-01`).
//!
//! Why: every engine extractor (Bedrock behaviour packs, KingsIsle WAD tables, Unity or Unreal
//! data tables) emits the same [`CodexEntry`], so knowing that a sighting is "a zombie: 20
//! health, 0.6 x 1.9 blocks, hunts the player from 35 blocks, hits for 3" needs no per-game
//! code above the extractor. [`to_blueprint`] maps an entry onto the frozen native lexicon:
//! disposition becomes a `reality.entity.*` marker, harm modes become `reality.hazard.*`
//! markers, and the numbers become `knowledge.prop.*` properties. A `ShadowEcsWorld` built from
//! the pack then spawns one node per sighting with these facts already attached, and live
//! readings still take precedence over them (`ShadowEcsWorld::apply_external_priors`).
//!
//! [`merge_archetypes`] replaces only archetypes whose provenance is
//! `ProvenanceOrigin::StaticAssetExtract`, so hand-seeded or live-verified archetypes in a pack
//! are never overwritten by a re-extraction. Fails closed: a label missing from the frozen
//! lexicon is an error, not a silently dropped fact.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, ModuleRegistry};
use crate::logical_contract::LogicalValue;
use crate::mimicry::BindingStatus;
use crate::native_lexicon::{ArchetypeBlueprint, NativeLabel};
use crate::ontology::ProvenanceOrigin;

/// Registered so turning extracted creature facts into lexicon archetypes is accountable.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.knowledge.entity-codex",
        inputs: &["codex-entries"],
        outputs: &["archetype-blueprints"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// How a creature treats the player before anything has happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodexDisposition {
    /// Targets the player unprovoked.
    Hostile,
    /// Attacks only once hurt or angered.
    Neutral,
    /// Never attacks; flees when hurt.
    Passive,
    /// Neither attacks nor flees (ambient, projectiles, vehicles).
    Inert,
    /// The extractor could not tell; treat with caution.
    Unclassified,
}

/// One kind of creature, as an installed asset states it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodexEntry {
    /// Game-qualified archetype id (`"minecraft:zombie"`).
    pub id: String,
    pub display_name: Option<String>,
    pub disposition: CodexDisposition,
    pub health_max: Option<f64>,
    /// `[width, height]` in the game's units.
    pub hitbox: Option<[f64; 2]>,
    pub move_speed: Option<f64>,
    pub aggro_radius: Option<f64>,
    pub attack_damage: Option<f64>,
    /// `melee`, `ranged`, `explosion`, `effect:<name>`, `summon`, `area_effect`, `unknown`.
    pub harm_modes: Vec<String>,
    pub targets: Vec<String>,
    pub targets_when_provoked: Vec<String>,
    pub avoids: Vec<String>,
    pub tempted_by: Vec<String>,
}

/// Skeleton path creature archetypes attach under (the `spatial_3d_zone` preset's occupants).
pub const OCCUPANTS_PATH: &str = "/world/active_zone/occupants";

fn label(raw: &str) -> Result<NativeLabel, String> {
    NativeLabel::parse(raw).map_err(|e| format!("entity_codex: {raw}: {e}"))
}

/// The lexicon blueprint for one entry: Candidate status, `StaticAssetExtract` provenance.
pub fn to_blueprint(e: &CodexEntry) -> Result<ArchetypeBlueprint, String> {
    let mut components = Vec::new();
    components.push(label(match e.disposition {
        CodexDisposition::Hostile => "reality.entity.hostile",
        CodexDisposition::Neutral => "reality.entity.neutral",
        CodexDisposition::Passive => "reality.entity.passive",
        CodexDisposition::Inert | CodexDisposition::Unclassified => "reality.entity.inert",
    })?);
    if e.disposition != CodexDisposition::Inert {
        components.push(label("reality.tier.mob")?);
    }
    for h in &e.harm_modes {
        let marker = match h.as_str() {
            "melee" => Some("reality.hazard.melee"),
            "ranged" => Some("reality.hazard.projectile"),
            "explosion" => Some("reality.hazard.explosion"),
            "area_effect" | "knockback_roar" => Some("reality.hazard.aoe"),
            s if s.starts_with("effect:") => Some("reality.hazard.status_effect"),
            _ => None,
        };
        if let Some(m) = marker {
            let l = label(m)?;
            if !components.contains(&l) {
                components.push(l);
            }
        }
    }
    let mut properties = BTreeMap::new();
    let mut put = |k: &str, v: Option<LogicalValue>| -> Result<(), String> {
        if let Some(v) = v {
            properties.insert(label(k)?, v);
        }
        Ok(())
    };
    let list = |v: &[String]| (!v.is_empty()).then(|| LogicalValue::Text(v.join("|")));
    put(
        "knowledge.prop.display_name",
        e.display_name.clone().map(LogicalValue::Text),
    )?;
    put(
        "knowledge.prop.health_max",
        e.health_max.map(LogicalValue::Float),
    )?;
    put(
        "knowledge.prop.hitbox_width",
        e.hitbox.map(|b| LogicalValue::Float(b[0])),
    )?;
    put(
        "knowledge.prop.hitbox_height",
        e.hitbox.map(|b| LogicalValue::Float(b[1])),
    )?;
    put(
        "knowledge.prop.move_speed",
        e.move_speed.map(LogicalValue::Float),
    )?;
    put(
        "knowledge.prop.aggro_radius",
        e.aggro_radius.map(LogicalValue::Float),
    )?;
    put(
        "knowledge.prop.attack_damage",
        e.attack_damage.map(LogicalValue::Float),
    )?;
    put("knowledge.prop.harm_modes", list(&e.harm_modes))?;
    put("knowledge.rel.targets", list(&e.targets))?;
    put(
        "knowledge.rel.targets_when_provoked",
        list(&e.targets_when_provoked),
    )?;
    put("knowledge.rel.avoids", list(&e.avoids))?;
    put("knowledge.rel.tempted_by", list(&e.tempted_by))?;
    Ok(ArchetypeBlueprint {
        parent_skeleton_path: OCCUPANTS_PATH.to_string(),
        components,
        properties,
        widget_kind: None,
        keep_out: false,
        status: BindingStatus::Candidate,
        provenance: ProvenanceOrigin::StaticAssetExtract,
        children: Vec::new(),
    })
}

/// Replaces the asset-extracted archetypes in `archetypes` with `entries`; hand-seeded and
/// live-observed archetypes (any other provenance) are kept, even when ids collide.
/// Returns `(added_or_replaced, kept_because_not_extracted)`.
pub fn merge_archetypes(
    archetypes: &mut BTreeMap<String, ArchetypeBlueprint>,
    entries: &[CodexEntry],
) -> Result<(usize, usize), String> {
    archetypes.retain(|_, b| b.provenance != ProvenanceOrigin::StaticAssetExtract);
    let (mut added, mut kept) = (0, 0);
    for e in entries {
        if archetypes.contains_key(&e.id) {
            kept += 1;
            continue;
        }
        archetypes.insert(e.id.clone(), to_blueprint(e)?);
        added += 1;
    }
    Ok((added, kept))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn zombie() -> CodexEntry {
        CodexEntry {
            id: "minecraft:zombie".into(),
            display_name: Some("Zombie".into()),
            disposition: CodexDisposition::Hostile,
            health_max: Some(20.0),
            hitbox: Some([0.6, 1.9]),
            move_speed: Some(0.23),
            aggro_radius: Some(35.0),
            attack_damage: Some(3.0),
            harm_modes: vec!["melee".into(), "effect:hunger".into()],
            targets: vec!["player".into(), "snowgolem".into()],
            targets_when_provoked: vec![],
            avoids: vec![],
            tempted_by: vec![],
        }
    }

    /// An entry lands on the frozen lexicon: disposition and harm markers, numeric facts,
    /// `|`-joined relations, Candidate status and asset provenance.
    #[test]
    fn a_codex_entry_becomes_a_lexicon_archetype() {
        let b = to_blueprint(&zombie()).unwrap();
        let has = |l: &str| b.components.contains(&NativeLabel::parse(l).unwrap());
        assert!(has("reality.entity.hostile") && has("reality.tier.mob"));
        assert!(has("reality.hazard.melee") && has("reality.hazard.status_effect"));
        let prop = |l: &str| b.properties.get(&NativeLabel::parse(l).unwrap()).cloned();
        assert_eq!(
            prop("knowledge.prop.health_max"),
            Some(LogicalValue::Float(20.0))
        );
        assert_eq!(
            prop("knowledge.prop.hitbox_height"),
            Some(LogicalValue::Float(1.9))
        );
        assert_eq!(
            prop("knowledge.rel.targets"),
            Some(LogicalValue::Text("player|snowgolem".into()))
        );
        assert_eq!(prop("knowledge.rel.avoids"), None, "empty lists are absent");
        assert_eq!(b.status, BindingStatus::Candidate);
        assert_eq!(b.provenance, ProvenanceOrigin::StaticAssetExtract);
        assert_eq!(b.parent_skeleton_path, OCCUPANTS_PATH);
    }

    /// Re-extraction replaces earlier extracted archetypes but never a hand-seeded one.
    #[test]
    fn merging_keeps_hand_seeded_archetypes() {
        let mut arch = BTreeMap::new();
        let mut seeded = to_blueprint(&zombie()).unwrap();
        seeded.provenance = ProvenanceOrigin::ManualSeed;
        arch.insert("minecraft:zombie".to_string(), seeded);
        let mut stale = zombie();
        stale.id = "minecraft:removed_mob".into();
        arch.insert(stale.id.clone(), to_blueprint(&stale).unwrap());
        let mut cow = zombie();
        cow.id = "minecraft:cow".into();
        cow.disposition = CodexDisposition::Passive;
        let (added, kept) = merge_archetypes(&mut arch, &[zombie(), cow]).unwrap();
        assert_eq!((added, kept), (1, 1));
        assert_eq!(
            arch["minecraft:zombie"].provenance,
            ProvenanceOrigin::ManualSeed
        );
        assert!(
            !arch.contains_key("minecraft:removed_mob"),
            "stale extract dropped"
        );
        assert!(arch.contains_key("minecraft:cow"));
    }
}
