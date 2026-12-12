#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `universal_name`: one game-neutral name for every thing a game has, and the shorthands that
//! reach it.
//!
//! The owner (2026-12-11): every game thing is decomposed into its branched simplest terms, such
//! as `service.auction@building.auctionhouse` for W101's Bazaar, so the universal logic and
//! tagging can name it, and a pack attaches the game's own names ("Bazaar", "The Bazaar") as
//! shorthands. Rungs, cards and goals name the universal name; packs fill it in.
//!
//! # Grammar
//! `subject[@host]`. Each part is a branch read from broad to narrow:
//! `class.term[.term...]`, lowercase ASCII letters, digits and `_`.
//! - The first segment is a frozen class from [`UNIVERSAL_CLASSES`]; every other term is free,
//!   because a fixed term list would be a second ontology to keep in sync with every game.
//! - `subject` is what the thing is or offers; `host` is what it lives in. `@` reads "at":
//!   `service.auction@building.auctionhouse` is the auction service at the auction-house
//!   building. A deeper host branch such as `building.auctionhouse.registry` is accepted.
//! - When two things share their universal terms, the narrowest term is the instance:
//!   `zone.hub.commons@world.wizard_city`.
//!
//! # One reality
//! A pack's `names.json` binds each universal name to a knowledge record the pack already
//! mounts (`/knowledge/topology/regions/BAZAAR`). It copies no display name or alias: the
//! [`NameBook`] reads the record's own `knowledge.prop.display_name` and
//! `knowledge.prop.aliases`, plus the record id, as shorthands. A binding may add a shorthand the
//! record lacks.
//!
//! # Fails closed
//! Unknown class, bad segment, a second `@`, a duplicate name, a binding to a record the pack
//! does not mount, or an over-long book are errors. A shorthand that two names share resolves
//! to an [`ResolveError::Ambiguous`] error, never to whichever name came first.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::knowledge_tables::KnowledgeStore;
use crate::logical_contract::LogicalValue;
use crate::native_lexicon::NativeLabel;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.names.universal",
        inputs: &["pack-names-json", "knowledge-store"],
        outputs: &["name-book"],
        subscribes: &[DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &["core.lexicon.knowledge-tables"],
};

/// Frozen first segments: the broad kinds every game's things fall into. Adding one is a
/// reviewed change, like adding a [`crate::native_lexicon::FROZEN_NATIVE_LEXICON`] label.
pub const UNIVERSAL_CLASSES: &[(&str, &str)] = &[
    ("world", "a whole map or realm"),
    ("zone", "an area inside a world"),
    ("building", "an enterable structure"),
    ("room", "a space inside a building"),
    (
        "station",
        "a fixed object the player uses, such as a workbench",
    ),
    (
        "service",
        "what a place or character offers: auction, shop, bank, crafting, travel",
    ),
    (
        "activity",
        "something the player does over time: quest, minigame, battle",
    ),
    ("character", "a non-player character"),
    ("creature", "an animal, pet or monster"),
    ("player", "the player or another player"),
    ("item", "a thing that can be held or stored"),
    ("currency", "a spendable pool such as gold or energy"),
    ("screen", "a menu, window or other user-interface view"),
];

/// Most segments in one part; W101's deepest client path has six.
const MAX_SEGMENTS: usize = 8;
/// Longest segment.
const MAX_SEGMENT_LEN: usize = 48;
/// Most bindings one pack's book holds.
pub const MAX_NAMES: usize = 4096;

/// A parsed universal name: `subject` segments and optional `host` segments.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UniversalName {
    subject: Vec<String>,
    host: Vec<String>,
}

fn parse_part(part: &str, raw: &str) -> Result<Vec<String>, String> {
    let segs: Vec<String> = part.split('.').map(ToString::to_string).collect();
    if segs.len() < 2 || segs.len() > MAX_SEGMENTS {
        return Err(format!(
            "'{raw}': each part needs a class and 1..={} terms",
            MAX_SEGMENTS - 1
        ));
    }
    for s in &segs {
        let ok = !s.is_empty()
            && s.len() <= MAX_SEGMENT_LEN
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !ok {
            return Err(format!(
                "'{raw}': segment '{s}' must be 1..={MAX_SEGMENT_LEN} of [a-z0-9_]"
            ));
        }
    }
    if !UNIVERSAL_CLASSES.iter().any(|(c, _)| *c == segs[0]) {
        return Err(format!("'{raw}': unknown class '{}'", segs[0]));
    }
    Ok(segs)
}

impl UniversalName {
    /// Parses `subject[@host]`, failing closed on anything outside the grammar.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut parts = raw.split('@');
        let subject = parse_part(parts.next().unwrap_or(""), raw)?;
        let host = match parts.next() {
            Some(h) => parse_part(h, raw)?,
            None => Vec::new(),
        };
        if parts.next().is_some() {
            return Err(format!("'{raw}': at most one '@'"));
        }
        Ok(Self { subject, host })
    }

    /// The subject's class (`service`).
    #[must_use]
    pub fn class(&self) -> &str {
        &self.subject[0]
    }

    /// The host's class (`building`), if the name has a host.
    #[must_use]
    pub fn host_class(&self) -> Option<&str> {
        self.host.first().map(String::as_str)
    }

    /// Whether `self` is `prefix` or a narrower branch of it, part by part:
    /// `service.auction@building.auctionhouse` is within `service.auction` and within
    /// `service.auction@building`.
    #[must_use]
    pub fn is_within(&self, prefix: &Self) -> bool {
        self.subject.starts_with(&prefix.subject) && self.host.starts_with(&prefix.host)
    }
}

impl fmt::Display for UniversalName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.subject.join("."))?;
        if !self.host.is_empty() {
            write!(f, "@{}", self.host.join("."))?;
        }
        Ok(())
    }
}

/// One `names.json` entry: a universal name, the knowledge record it stands for, and any
/// shorthand the record itself lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameBinding {
    /// Universal name, e.g. `service.auction@building.auctionhouse`.
    pub name: String,
    /// Knowledge record path the pack mounts, e.g. `/knowledge/topology/regions/BAZAAR`.
    pub record: String,
    /// Extra shorthands; display name, aliases and record id are read from the record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shorthands: Vec<String>,
}

/// A pack's `names.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackNames {
    /// Format version; 1.
    pub schema_version: u32,
    /// Bindings.
    pub names: Vec<NameBinding>,
}

impl PackNames {
    /// Parses a `names.json` document.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let names: Self =
            serde_json::from_str(raw).map_err(|e| format!("names JSON parse error: {e}"))?;
        if names.schema_version != 1 {
            return Err(format!(
                "names schema_version {} (expected 1)",
                names.schema_version
            ));
        }
        Ok(names)
    }
}

/// Why a shorthand did not resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// No name has this shorthand.
    Unknown,
    /// Two or more names share it; listed so a caller can say which.
    Ambiguous(Vec<UniversalName>),
}

/// Shorthand key: lowercase, with runs of whitespace, `_`, `-` and `/` folded to one space,
/// so "The Bazaar", "the_bazaar" and "THE  BAZAAR" meet.
fn fold(text: &str) -> String {
    let mut out = String::new();
    for word in text
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-' || c == '/')
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word.to_lowercase());
    }
    out
}

/// A pack's resolved names: universal name to record, and folded shorthand to names.
#[derive(Debug, Clone, Default)]
pub struct NameBook {
    records: BTreeMap<UniversalName, String>,
    shorthands: BTreeMap<String, Vec<UniversalName>>,
}

impl NameBook {
    /// Builds the book, checking each binding against the pack's mounted records.
    pub fn build(names: &PackNames, store: &KnowledgeStore) -> Result<Self, String> {
        if names.names.len() > MAX_NAMES {
            return Err(format!("more than {MAX_NAMES} names"));
        }
        let display = NativeLabel::parse("knowledge.prop.display_name")?;
        let aliases = NativeLabel::parse("knowledge.prop.aliases")?;
        let mut book = Self::default();
        for b in &names.names {
            let name = UniversalName::parse(&b.name)?;
            let props = store.get(&b.record).ok_or_else(|| {
                format!("'{}' binds to '{}', which no mount loads", b.name, b.record)
            })?;
            if book
                .records
                .insert(name.clone(), b.record.clone())
                .is_some()
            {
                return Err(format!("duplicate name '{name}'"));
            }
            let mut keys: Vec<String> = b.shorthands.clone();
            keys.push(b.record.rsplit('/').next().unwrap_or("").to_string());
            if let Some(LogicalValue::Text(t)) = props.get(&display) {
                keys.push(t.clone());
            }
            if let Some(LogicalValue::Text(t)) = props.get(&aliases) {
                keys.extend(t.split('|').map(ToString::to_string));
            }
            for k in keys.iter().map(|k| fold(k)).filter(|k| !k.is_empty()) {
                let slot = book.shorthands.entry(k).or_default();
                if !slot.contains(&name) {
                    slot.push(name.clone());
                }
            }
        }
        Ok(book)
    }

    /// Resolves a universal name or any shorthand to its universal name.
    pub fn resolve(&self, text: &str) -> Result<&UniversalName, ResolveError> {
        if let Ok(name) = UniversalName::parse(text.trim()) {
            if let Some((n, _)) = self.records.get_key_value(&name) {
                return Ok(n);
            }
        }
        match self.shorthands.get(&fold(text)).map(Vec::as_slice) {
            Some([one]) => Ok(one),
            Some(many) if !many.is_empty() => Err(ResolveError::Ambiguous(many.to_vec())),
            _ => Err(ResolveError::Unknown),
        }
    }

    /// The knowledge record a universal name stands for.
    #[must_use]
    pub fn record(&self, name: &UniversalName) -> Option<&str> {
        self.records.get(name).map(String::as_str)
    }

    /// Every name within `prefix` (for example all `service.auction` anywhere).
    pub fn within<'a>(
        &'a self,
        prefix: &'a UniversalName,
    ) -> impl Iterator<Item = &'a UniversalName> + 'a {
        self.records.keys().filter(move |n| n.is_within(prefix))
    }

    /// Names in the book.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the book is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge_tables::KnowledgeMountSpec;

    fn store() -> KnowledgeStore {
        let spec: KnowledgeMountSpec = serde_json::from_str(
            r#"{ "mount_id": "t.regions", "source": "t.json", "records": "/zones",
                 "id_fields": ["zone_id"], "path": "/knowledge/topology/regions",
                 "status": "Candidate",
                 "fields": { "display_name": "knowledge.prop.display_name",
                             "aliases": "knowledge.prop.aliases" } }"#,
        )
        .expect("spec");
        let doc: serde_json::Value = serde_json::from_str(
            r#"{ "zones": [
                { "zone_id": "BAZAAR", "display_name": "Bazaar", "aliases": ["The Bazaar"] },
                { "zone_id": "COMMONS", "display_name": "The Commons", "aliases": ["Hub"] },
                { "zone_id": "RAVENWOOD", "display_name": "Ravenwood", "aliases": ["Hub"] } ] }"#,
        )
        .expect("doc");
        let mut s = KnowledgeStore::default();
        s.load(&spec, &doc).expect("load");
        s
    }

    fn book() -> NameBook {
        let names = PackNames::from_json(
            r#"{ "schema_version": 1, "names": [
              { "name": "service.auction@building.auctionhouse",
                "record": "/knowledge/topology/regions/BAZAAR", "shorthands": ["auction house"] },
              { "name": "zone.hub.commons@world.wizard_city",
                "record": "/knowledge/topology/regions/COMMONS" },
              { "name": "zone.school.ravenwood@world.wizard_city",
                "record": "/knowledge/topology/regions/RAVENWOOD" } ] }"#,
        )
        .expect("names");
        NameBook::build(&names, &store()).expect("book")
    }

    #[test]
    fn the_owners_example_parses_and_round_trips() {
        for raw in [
            "service.auction@building.auctionhouse.registry",
            "service.auction@building.auctionhouse",
            "item.reagent",
        ] {
            let n = UniversalName::parse(raw).expect(raw);
            assert_eq!(n.to_string(), raw);
        }
        let n = UniversalName::parse("service.auction@building.auctionhouse").expect("name");
        assert_eq!((n.class(), n.host_class()), ("service", Some("building")));
    }

    #[test]
    fn names_outside_the_grammar_fail_closed() {
        for bad in [
            "",
            "service",
            "Service.auction",
            "shop.auction",
            "service.auction@@building.x",
            "service.auction@building.x@world.y",
            "service..auction",
            "service.auction house",
        ] {
            assert!(UniversalName::parse(bad).is_err(), "{bad} should fail");
        }
    }

    #[test]
    fn game_names_resolve_to_the_universal_name_from_the_record_itself() {
        let book = book();
        let bazaar = UniversalName::parse("service.auction@building.auctionhouse").expect("n");
        for text in [
            "Bazaar",
            "the bazaar",
            "THE  BAZAAR",
            "BAZAAR",
            "auction_house",
            "service.auction@building.auctionhouse",
        ] {
            assert_eq!(book.resolve(text), Ok(&bazaar), "{text}");
        }
        assert_eq!(
            book.record(&bazaar),
            Some("/knowledge/topology/regions/BAZAAR")
        );
        assert_eq!(book.resolve("Unicorn Way"), Err(ResolveError::Unknown));
    }

    #[test]
    fn a_shared_shorthand_is_ambiguous_not_first_come() {
        match book().resolve("hub") {
            Err(ResolveError::Ambiguous(names)) => assert_eq!(names.len(), 2),
            other => panic!("expected ambiguity, got {other:?}"),
        }
    }

    #[test]
    fn branches_select_every_name_under_a_prefix() {
        let book = book();
        let zones = UniversalName::parse("zone.hub@world.wizard_city").expect("prefix");
        assert_eq!(book.within(&zones).count(), 1);
        let anywhere = UniversalName::parse("zone.school").expect("prefix");
        assert_eq!(book.within(&anywhere).count(), 1);
    }

    #[test]
    fn a_binding_to_an_unmounted_record_or_a_duplicate_name_is_refused() {
        let missing = PackNames::from_json(
            r#"{ "schema_version": 1, "names": [
              { "name": "service.bank@building.vault", "record": "/knowledge/topology/regions/VAULT" } ] }"#,
        )
        .expect("names");
        assert!(NameBook::build(&missing, &store()).is_err());
        let dup = PackNames::from_json(
            r#"{ "schema_version": 1, "names": [
              { "name": "zone.hub@world.x", "record": "/knowledge/topology/regions/BAZAAR" },
              { "name": "zone.hub@world.x", "record": "/knowledge/topology/regions/COMMONS" } ] }"#,
        )
        .expect("names");
        assert!(NameBook::build(&dup, &store()).is_err());
    }

    /// The W101 pack's own names.json resolves against the regions its lexicon mounts:
    /// "Bazaar" and the client's own path for it reach the auction service.
    #[test]
    fn the_w101_pack_names_resolve_against_its_mounted_topology() {
        let lexicon = crate::native_lexicon::GameLexiconPack::from_json(include_str!(
            "../../../games/w101/lexicon.json"
        ))
        .expect("lexicon");
        let topology: serde_json::Value =
            serde_json::from_str(include_str!("../../../games/w101/world_topology.json"))
                .expect("topology");
        let mut store = KnowledgeStore::default();
        for m in lexicon
            .knowledge_mounts
            .iter()
            .filter(|m| m.source == "world_topology.json")
        {
            store.load(m, &topology).expect("mount");
        }
        let names =
            PackNames::from_json(include_str!("../../../games/w101/names.json")).expect("names");
        let book = NameBook::build(&names, &store).expect("book");
        let bazaar = UniversalName::parse("service.auction@building.auctionhouse").expect("n");
        for text in [
            "Bazaar",
            "The Bazaar",
            "WizardCity/WC_Streets/Interiors/WC_OldeTown_AuctionHouse",
        ] {
            assert_eq!(book.resolve(text), Ok(&bazaar), "{text}");
        }
    }

    /// Minecraft has no fixed places: its names stand for kinds compiled from the installed
    /// game (dimensions, structures), and the player's own words reach them.
    #[test]
    fn the_minecraft_pack_names_resolve_against_its_compiled_places() {
        let lexicon = crate::native_lexicon::GameLexiconPack::from_json(include_str!(
            "../../../games/minecraft/lexicon.json"
        ))
        .expect("lexicon");
        let places: serde_json::Value =
            serde_json::from_str(include_str!("../../../games/minecraft/places.json"))
                .expect("places");
        let mut store = KnowledgeStore::default();
        for m in lexicon
            .knowledge_mounts
            .iter()
            .filter(|m| m.source == "places.json")
        {
            store.load(m, &places).expect("mount");
        }
        let names = PackNames::from_json(include_str!("../../../games/minecraft/names.json"))
            .expect("names");
        let book = NameBook::build(&names, &store).expect("book");
        for (text, name) in [
            ("Netherworld", "world.nether"),
            ("The End", "world.the_end"),
            ("overworld", "world.overworld"),
            ("Ancient City", "zone.ancient_city"),
            ("villages", "zone.village"),
            ("Village", "zone.village"),
            ("Bastion", "building.bastion_remnant"),
        ] {
            match book.resolve(text) {
                Ok(n) => assert_eq!(n.to_string(), name, "{text}"),
                Err(e) if text == "villages" => assert_eq!(e, ResolveError::Unknown),
                Err(e) => panic!("{text}: {e:?}"),
            }
        }
        let structures = UniversalName::parse("building.fortress").expect("prefix");
        assert_eq!(book.within(&structures).count(), 1);
    }
}
