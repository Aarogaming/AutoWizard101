//! `pack_store`: Embedded transactional `redb` store for game packs/WAL
//! and `rstar` R*-tree spatial index for fast `O(log N)` entity/obstacle queries.

use redb::{Database, TableDefinition};
use rstar::{RTree, RTreeObject, AABB};
use std::path::Path;

const PACKS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("maelstrom_packs");

/// Pure-Rust transactional embedded store backed by `redb`.
pub struct PackStore {
    db: Database,
}

impl PackStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let db = Database::create(path).map_err(|e| format!("redb open failed: {e}"))?;
        let tx = db
            .begin_write()
            .map_err(|e| format!("redb init tx failed: {e}"))?;
        {
            let _ = tx
                .open_table(PACKS_TABLE)
                .map_err(|e| format!("redb table failed: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("redb commit failed: {e}"))?;
        Ok(Self { db })
    }

    pub fn put_json(&self, key: &str, json: &str) -> Result<(), String> {
        let tx = self
            .db
            .begin_write()
            .map_err(|e| format!("redb write tx failed: {e}"))?;
        {
            let mut table = tx
                .open_table(PACKS_TABLE)
                .map_err(|e| format!("redb table failed: {e}"))?;
            table
                .insert(key, json)
                .map_err(|e| format!("redb insert failed: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("redb commit failed: {e}"))?;
        Ok(())
    }

    pub fn get_json(&self, key: &str) -> Result<Option<String>, String> {
        let tx = self
            .db
            .begin_read()
            .map_err(|e| format!("redb read tx failed: {e}"))?;
        let table = tx
            .open_table(PACKS_TABLE)
            .map_err(|e| format!("redb table failed: {e}"))?;
        let val = table
            .get(key)
            .map_err(|e| format!("redb get failed: {e}"))?;
        Ok(val.map(|g| g.value().to_string()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndexedEntity {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
}

impl RTreeObject for IndexedEntity {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        AABB::from_corners(
            [self.x - self.radius, self.y - self.radius],
            [self.x + self.radius, self.y + self.radius],
        )
    }
}

/// R*-tree spatial index for fast bounding-box corridor queries over dense entities.
#[derive(Debug, Default)]
pub struct RStarSpatialIndex {
    tree: RTree<IndexedEntity>,
}

impl RStarSpatialIndex {
    pub fn bulk_load(entities: Vec<IndexedEntity>) -> Self {
        Self {
            tree: RTree::bulk_load(entities),
        }
    }

    pub fn query_corridor(
        &self,
        min_x: f64,
        min_y: f64,
        max_x: f64,
        max_y: f64,
    ) -> Vec<&IndexedEntity> {
        let aabb = AABB::from_corners([min_x, min_y], [max_x, max_y]);
        self.tree.locate_in_envelope_intersecting(&aabb).collect()
    }

    pub fn len(&self) -> usize {
        self.tree.size()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.size() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redb_pack_store_roundtrips_json() {
        let dir = std::env::temp_dir().join(format!("maelstrom-redb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("packs.redb");
        {
            let store = PackStore::open(&db_path).unwrap();
            store
                .put_json("generic-rpg", r#"{"game":"generic-rpg"}"#)
                .unwrap();
            assert_eq!(
                store.get_json("generic-rpg").unwrap().as_deref(),
                Some(r#"{"game":"generic-rpg"}"#)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rstar_spatial_index_queries_corridor() {
        let idx = RStarSpatialIndex::bulk_load(vec![
            IndexedEntity {
                id: "mob-a".into(),
                x: 10.0,
                y: 5.0,
                radius: 2.0,
            },
            IndexedEntity {
                id: "mob-b".into(),
                x: 100.0,
                y: 100.0,
                radius: 2.0,
            },
        ]);
        let hits = idx.query_corridor(0.0, 0.0, 20.0, 10.0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "mob-a");
    }
}
