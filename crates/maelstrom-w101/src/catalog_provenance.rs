//! `catalog_provenance`: where each value in an exported W101 domain catalog comes from.
//!
//! # Why it exists
//! The W101 catalogs exported to `games/w101/*.json` mix three kinds of value: game facts copied
//! from a recorded or published source, Maelstrom's own policy choices (reserves, retries,
//! caps), and numbers nobody has sourced yet. Read without labels, all three look equally
//! authoritative. Each catalog therefore carries a [`CatalogProvenance`] block, and
//! `tests/catalog_provenance_tests.rs` fails when a top-level catalog field has no label or
//! names a source the block does not define (GARDEN-DATA-RECONCILE-01 follow-up, 2026-12-02).
//!
//! # Labels
//! A field maps to a key of `sources`, or to [`UNSOURCED`]. Shared source IDs:
//! - [`MAELSTROM_POLICY`]: a setting chosen by Maelstrom's authors, not a claim about the game;
//! - [`UNSOURCED`]: a claimed game fact with no recorded source; treat as a hypothesis.
//!
//! # Fail-closed behavior
//! `status` stays [`STATUS_UNVERIFIED`] until a recorded session qualifies the catalog's game
//! facts. Consumers must not treat an unverified catalog's game facts as qualified.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.catalog.provenance",
        inputs: &["catalog-field"],
        outputs: &["provenance-label"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// Field label for a claimed game fact without a recorded source.
pub const UNSOURCED: &str = "unsourced";
/// Source ID for Maelstrom's own policy settings.
pub const MAELSTROM_POLICY: &str = "maelstrom-policy";
/// Catalog status until a recorded session qualifies its game facts.
pub const STATUS_UNVERIFIED: &str = "unverified";

/// Provenance block embedded in an exported catalog.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CatalogProvenance {
    /// [`STATUS_UNVERIFIED`] until a recorded session qualifies the game facts.
    pub status: String,
    /// Source ID -> what the source is (file, digest, page).
    pub sources: BTreeMap<String, String>,
    /// Top-level catalog field -> source ID or [`UNSOURCED`].
    pub fields: BTreeMap<String, String>,
}

impl CatalogProvenance {
    /// Unverified block with the shared [`MAELSTROM_POLICY`] source defined.
    pub fn unverified() -> Self {
        let mut sources = BTreeMap::new();
        sources.insert(
            MAELSTROM_POLICY.to_string(),
            "setting chosen by Maelstrom's authors; not a claim about the game".to_string(),
        );
        Self {
            status: STATUS_UNVERIFIED.to_string(),
            sources,
            fields: BTreeMap::new(),
        }
    }

    /// Adds a source definition.
    pub fn source(mut self, id: &str, description: &str) -> Self {
        self.sources.insert(id.to_string(), description.to_string());
        self
    }

    /// Labels a top-level field with a source ID or [`UNSOURCED`].
    pub fn field(mut self, name: &str, source_id: &str) -> Self {
        self.fields.insert(name.to_string(), source_id.to_string());
        self
    }

    /// Returns the first label that names an undefined source, if any.
    pub fn undefined_label(&self) -> Option<(&str, &str)> {
        self.fields
            .iter()
            .find(|(_, src)| src.as_str() != UNSOURCED && !self.sources.contains_key(*src))
            .map(|(f, s)| (f.as_str(), s.as_str()))
    }
}
