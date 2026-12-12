#![forbid(unsafe_code)]
//! `pet_talent_calculator`: pet talent amounts from pet attributes. Offline arithmetic only.
//!
//! `amount = (2 * (stat_1 + stat_2) + power) * modifier`, rounded to two decimals. The formula and
//! modifiers are carried over from the retired `tools/pet_talent_calculator.py`, which attributed
//! them to `petStatCalc.js` in Wizard101-Utilities. They have not been checked against the game.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.pet.talent-amounts",
        inputs: &["pet-attributes"],
        outputs: &["talent-amounts"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// A pet's five attributes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetAttributes {
    /// Strength.
    pub strength: f64,
    /// Intellect.
    pub intellect: f64,
    /// Agility.
    pub agility: f64,
    /// Will.
    pub will: f64,
    /// Power.
    pub power: f64,
}

impl Default for PetAttributes {
    fn default() -> Self {
        Self {
            strength: 255.0,
            intellect: 250.0,
            agility: 260.0,
            will: 260.0,
            power: 250.0,
        }
    }
}

/// The attribute a talent scales with, besides power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PetStat {
    /// Strength.
    Strength,
    /// Agility.
    Agility,
    /// Will.
    Will,
}

impl PetAttributes {
    fn get(&self, stat: PetStat) -> f64 {
        match stat {
            PetStat::Strength => self.strength,
            PetStat::Agility => self.agility,
            PetStat::Will => self.will,
        }
    }
}

/// One known talent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetTalent {
    /// Talent name, matched exactly.
    pub name: &'static str,
    /// Category such as `Damage` or `Resist`.
    pub kind: &'static str,
    /// School the amount applies to.
    pub school: &'static str,
    /// The two scaling attributes.
    pub stats: (PetStat, PetStat),
    /// Multiplier; `0.0` marks a talent with no computed amount.
    pub modifier: f64,
}

impl PetTalent {
    /// The talent's amount for these attributes, rounded to two decimals.
    #[must_use]
    pub fn value(&self, pet: &PetAttributes) -> f64 {
        if self.modifier == 0.0 {
            return 0.0;
        }
        let raw =
            (2.0 * (pet.get(self.stats.0) + pet.get(self.stats.1)) + pet.power) * self.modifier;
        // Decimal formatting rounds the exact binary value, as the Python `round(raw, 2)` did.
        format!("{raw:.2}").parse().unwrap_or(raw)
    }
}

const fn talent(
    name: &'static str,
    kind: &'static str,
    school: &'static str,
    stats: (PetStat, PetStat),
    modifier: f64,
) -> PetTalent {
    PetTalent {
        name,
        kind,
        school,
        stats,
        modifier,
    }
}

const RESIST: (PetStat, PetStat) = (PetStat::Strength, PetStat::Agility);
const DAMAGE: (PetStat, PetStat) = (PetStat::Strength, PetStat::Will);
/// Divisor of the "Giver" damage talents, kept digit for digit from the source table.
const GIVER: f64 = 3.0 / 666.6667;

/// The talents the retired tool knew about.
pub const STANDARD_TALENTS: [PetTalent; 8] = [
    talent("Spell-Proof", "Resist", "Universal", RESIST, 2.0 / 250.0),
    talent("Spell-Defying", "Resist", "Universal", RESIST, 1.0 / 250.0),
    talent("Fire-Dealer", "Damage", "Fire", DAMAGE, 3.0 / 400.0),
    talent("Fire-Giver", "Damage", "Fire", DAMAGE, GIVER),
    talent("Pain-Giver", "Damage", "Universal", DAMAGE, GIVER),
    talent("Storm-Dealer", "Damage", "Storm", DAMAGE, 3.0 / 400.0),
    talent("Storm-Giver", "Damage", "Storm", DAMAGE, GIVER),
    talent(
        "Mighty",
        "Selfish",
        "Universal",
        (PetStat::Strength, PetStat::Strength),
        0.0,
    ),
];

/// Looks up a talent by exact name.
#[must_use]
pub fn find_talent(name: &str) -> Option<&'static PetTalent> {
    STANDARD_TALENTS.iter().find(|t| t.name == name)
}

/// Owned serializable entry for [`PetTalentCatalogPack`] (`games/w101/pet_talents.json`, `ROADMAP` O1.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetTalentEntry {
    /// Talent name matched exactly (`"Spell-Proof"`).
    pub name: String,
    /// Category (`"Resist"`, `"Damage"`, `"Selfish"`).
    pub kind: String,
    /// Target school (`"Universal"`, `"Fire"`, `"Storm"`).
    pub school: String,
    /// Two scaling pet stats.
    pub stats: (PetStat, PetStat),
    /// Multiplier (`0.0` marks a selfish/stat-cap talent with no direct amount).
    pub modifier: f64,
}

impl PetTalentEntry {
    /// Computes the rounded two-decimal amount for `pet`, matching [`PetTalent::value`].
    #[must_use]
    pub fn value(&self, pet: &PetAttributes) -> f64 {
        if self.modifier == 0.0 {
            return 0.0;
        }
        let raw =
            (2.0 * (pet.get(self.stats.0) + pet.get(self.stats.1)) + pet.power) * self.modifier;
        format!("{raw:.2}").parse().unwrap_or(raw)
    }
}

/// Externalizable W101 pet talent catalog (`games/w101/pet_talents.json`, `ROADMAP` O1.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PetTalentCatalogPack {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Workspace identifier (`"w101"`).
    pub workspace_id: String,
    /// Exported talent definitions.
    pub talents: Vec<PetTalentEntry>,
    /// Field-level provenance (`catalog_provenance`).
    pub provenance: crate::catalog_provenance::CatalogProvenance,
}

impl PetTalentCatalogPack {
    /// Exports [`STANDARD_TALENTS`] with provenance metadata.
    #[must_use]
    pub fn w101_default() -> Self {
        let talents = STANDARD_TALENTS
            .iter()
            .map(|t| PetTalentEntry {
                name: t.name.to_string(),
                kind: t.kind.to_string(),
                school: t.school.to_string(),
                stats: t.stats,
                modifier: t.modifier,
            })
            .collect();
        Self {
            schema_version: 1,
            workspace_id: "w101".to_string(),
            talents,
            provenance: crate::catalog_provenance::CatalogProvenance::unverified()
                .source(
                    "wizard101-utilities-petstatcalc",
                    "carried over from retired tools/pet_talent_calculator.py (attributed to petStatCalc.js in Wizard101-Utilities); unverified against live client",
                )
                .field("talents", "wizard101-utilities-petstatcalc"),
        }
    }

    /// Totals by `(kind, school)` evaluated from this externalized JSON catalog.
    pub fn pool_summary<'a>(
        &self,
        names: &[&'a str],
        pet: &PetAttributes,
    ) -> Result<BTreeMap<(String, String), f64>, &'a str> {
        let mut summary = BTreeMap::new();
        for &name in names {
            let found = self.talents.iter().find(|t| t.name == name).ok_or(name)?;
            if found.modifier != 0.0 {
                *summary
                    .entry((found.kind.clone(), found.school.clone()))
                    .or_insert(0.0) += found.value(pet);
            }
        }
        Ok(summary)
    }
}

/// Totals by `(kind, school)` for a pet's talents. Zero-modifier talents add nothing. An unknown
/// name is an error, so a misspelling cannot read as a pet without that talent.
pub fn pool_summary<'a>(
    names: &[&'a str],
    pet: &PetAttributes,
) -> Result<BTreeMap<(&'static str, &'static str), f64>, &'a str> {
    let mut summary = BTreeMap::new();
    for &name in names {
        let found = find_talent(name).ok_or(name)?;
        if found.modifier != 0.0 {
            *summary.entry((found.kind, found.school)).or_insert(0.0) += found.value(pet);
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(name: &str, pet: &PetAttributes) -> f64 {
        find_talent(name).map_or(f64::NAN, |t| t.value(pet))
    }

    #[test]
    fn amounts_match_the_retired_python_outputs() {
        let max = PetAttributes::default();
        assert_eq!(value("Spell-Proof", &max), 10.24);
        assert_eq!(value("Spell-Defying", &max), 5.12);
        assert_eq!(value("Fire-Dealer", &max), 9.6);
        assert_eq!(value("Fire-Giver", &max), 5.76);
        assert_eq!(value("Mighty", &max), 0.0);
    }

    #[test]
    fn pool_totals_group_by_kind_and_school_and_reject_unknown_names() {
        let pet = PetAttributes::default();
        let names = ["Spell-Proof", "Spell-Defying", "Fire-Dealer", "Mighty"];
        let totals = pool_summary(&names, &pet).unwrap_or_default();
        assert_eq!(totals.len(), 2);
        assert_eq!(totals.get(&("Damage", "Fire")), Some(&9.6));
        let resist = totals.get(&("Resist", "Universal")).copied().unwrap_or(0.0);
        assert!((resist - 15.36).abs() < 1e-9);
        assert_eq!(
            pool_summary(&["Fire-Dealr"], &pet).err(),
            Some("Fire-Dealr")
        );
    }

    #[test]
    fn externalized_pet_talent_catalog_round_trips_and_matches_static_table() {
        let pack = PetTalentCatalogPack::w101_default();
        let json = serde_json::to_string_pretty(&pack).expect("serialize");
        let parsed: PetTalentCatalogPack = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, pack);

        let pet = PetAttributes::default();
        let names = ["Spell-Proof", "Spell-Defying", "Fire-Dealer", "Mighty"];
        let from_static = pool_summary(&names, &pet).expect("static summary");
        let from_pack = parsed.pool_summary(&names, &pet).expect("pack summary");
        assert_eq!(
            from_pack.get(&("Damage".into(), "Fire".into())),
            from_static.get(&("Damage", "Fire"))
        );
        assert_eq!(
            from_pack.get(&("Resist".into(), "Universal".into())),
            from_static.get(&("Resist", "Universal"))
        );
    }
}
