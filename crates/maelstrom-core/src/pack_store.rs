//! `pack_store`: Embedded transactional `redb` store for game packs/WAL and a small
//! dependency-free 2-D index for bounding-box corridor queries over entities.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.storage.pack-store",
        inputs: &["pack-json", "entities"],
        outputs: &["stored-values", "corridor-hits"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use redb::{Database, TableDefinition};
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

/// Spatial 2D entity entry indexed by [`RStarSpatialIndex`].
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedEntity {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
}

impl IndexedEntity {
    fn left(&self) -> f64 {
        self.x - self.radius
    }
}

/// Bounding-box corridor queries over entities, without external crates. Entities are sorted by
/// their left edge; a query binary-searches past every entity starting right of the corridor and
/// checks the rest, so it reads only candidates that can overlap on x. Replaces an `rstar`
/// R*-tree whose `heapless` 0.8 dependency carried ten unsoundness advisories (RUSTSEC-2026-0574
/// to -0582); the public API is unchanged. Entities with a non-finite position or radius are
/// dropped at load, so no query can return them.
#[derive(Debug, Default)]
pub struct RStarSpatialIndex {
    by_left: Vec<IndexedEntity>,
}

impl RStarSpatialIndex {
    pub fn bulk_load(entities: Vec<IndexedEntity>) -> Self {
        let mut by_left: Vec<IndexedEntity> = entities
            .into_iter()
            .filter(|e| {
                e.x.is_finite() && e.y.is_finite() && e.radius.is_finite() && e.radius >= 0.0
            })
            .collect();
        by_left.sort_by(|a, b| a.left().total_cmp(&b.left()));
        Self { by_left }
    }

    /// Every entity whose square bounds (centre ± radius) touch the corridor, edges included.
    pub fn query_corridor(
        &self,
        min_x: f64,
        min_y: f64,
        max_x: f64,
        max_y: f64,
    ) -> Vec<&IndexedEntity> {
        let (min_x, max_x) = (min_x.min(max_x), min_x.max(max_x));
        let (min_y, max_y) = (min_y.min(max_y), min_y.max(max_y));
        let end = self.by_left.partition_point(|e| e.left() <= max_x);
        self.by_left[..end]
            .iter()
            .filter(|e| {
                e.x + e.radius >= min_x && e.y - e.radius <= max_y && e.y + e.radius >= min_y
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.by_left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_left.is_empty()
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

    #[test]
    fn corridor_index_matches_a_brute_force_scan() {
        // Deterministic pseudo-random entities and corridors; every query must equal a full scan.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f64 / 10.0
        };
        let entities: Vec<IndexedEntity> = (0..500)
            .map(|i| IndexedEntity {
                id: format!("e{i}"),
                x: next(),
                y: next(),
                radius: next() / 50.0,
            })
            .collect();
        let idx = RStarSpatialIndex::bulk_load(entities.clone());
        assert_eq!(idx.len(), 500);
        for _ in 0..200 {
            let (a, b, c, d) = (next(), next(), next(), next());
            let mut got: Vec<&str> = idx
                .query_corridor(a, b, c, d)
                .iter()
                .map(|e| e.id.as_str())
                .collect();
            let (lx, hx, ly, hy) = (a.min(c), a.max(c), b.min(d), b.max(d));
            let mut want: Vec<&str> = entities
                .iter()
                .filter(|e| {
                    e.x - e.radius <= hx
                        && e.x + e.radius >= lx
                        && e.y - e.radius <= hy
                        && e.y + e.radius >= ly
                })
                .map(|e| e.id.as_str())
                .collect();
            got.sort_unstable();
            want.sort_unstable();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn corridor_index_touching_edges_count_and_bad_entities_are_dropped() {
        let idx = RStarSpatialIndex::bulk_load(vec![
            IndexedEntity {
                id: "edge".into(),
                x: 12.0,
                y: 5.0,
                radius: 2.0,
            },
            IndexedEntity {
                id: "nan".into(),
                x: f64::NAN,
                y: 5.0,
                radius: 1.0,
            },
            IndexedEntity {
                id: "neg".into(),
                x: 5.0,
                y: 5.0,
                radius: -1.0,
            },
        ]);
        assert_eq!(idx.len(), 1);
        assert_eq!(idx.query_corridor(0.0, 0.0, 10.0, 10.0)[0].id, "edge");
        assert!(RStarSpatialIndex::bulk_load(vec![])
            .query_corridor(0.0, 0.0, 1.0, 1.0)
            .is_empty());
    }
}
