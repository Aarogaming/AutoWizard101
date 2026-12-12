//! `knowledge_index`: Immutable, revision-pinned in-memory knowledge index borrowed per tick.
//!
//! Replaces per-tick JSON reconstruction with one-time index compilation per accepted
//! `pack_revision` so decision evaluators borrow facts in O(log N) / O(1) without allocations.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.knowledge.revision-index",
        inputs: &["knowledge-records"],
        outputs: &["entity-lookup"],
        subscribes: &[crate::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeEntityRecord {
    pub entity_id: String,
    pub domain_id: String,
    pub kind: String,
    pub display_name: String,
    pub attributes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeRelationshipRecord {
    pub relationship_id: String,
    pub subject_entity_id: String,
    pub relation_type: String,
    pub object_entity_id: String,
}

/// Immutable per-revision snapshot borrowed by evaluators across a decision tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeRevisionIndex {
    pub game_id: String,
    pub pack_revision: String,
    pub entities_by_id: BTreeMap<String, KnowledgeEntityRecord>,
    pub entity_ids_by_name: BTreeMap<String, String>,
    pub outgoing_edges: BTreeMap<String, Vec<KnowledgeRelationshipRecord>>,
}

impl KnowledgeRevisionIndex {
    pub fn build(
        game_id: impl Into<String>,
        pack_revision: impl Into<String>,
        entities: Vec<KnowledgeEntityRecord>,
        relationships: Vec<KnowledgeRelationshipRecord>,
    ) -> Self {
        let mut entities_by_id = BTreeMap::new();
        let mut entity_ids_by_name = BTreeMap::new();
        for entity in entities {
            entity_ids_by_name.insert(
                entity.display_name.trim().to_lowercase(),
                entity.entity_id.clone(),
            );
            entities_by_id.insert(entity.entity_id.clone(), entity);
        }

        let mut outgoing_edges: BTreeMap<String, Vec<KnowledgeRelationshipRecord>> =
            BTreeMap::new();
        for rel in relationships {
            outgoing_edges
                .entry(rel.subject_entity_id.clone())
                .or_default()
                .push(rel);
        }

        Self {
            game_id: game_id.into(),
            pack_revision: pack_revision.into(),
            entities_by_id,
            entity_ids_by_name,
            outgoing_edges,
        }
    }

    pub fn borrow_entity(&self, entity_id: &str) -> Option<&KnowledgeEntityRecord> {
        self.entities_by_id.get(entity_id)
    }

    pub fn borrow_by_name(&self, display_name: &str) -> Option<&KnowledgeEntityRecord> {
        let id = self
            .entity_ids_by_name
            .get(&display_name.trim().to_lowercase())?;
        self.entities_by_id.get(id)
    }

    pub fn borrow_outgoing(&self, entity_id: &str) -> &[KnowledgeRelationshipRecord] {
        self.outgoing_edges
            .get(entity_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}
