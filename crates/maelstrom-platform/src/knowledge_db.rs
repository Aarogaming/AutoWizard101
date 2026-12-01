//! `knowledge_db`: Native Rust SQLite compiler for `research/game_knowledge_schema.sql`
//! using `rusqlite` (replaces `tools/build_knowledge_db.py` in desktop packaging).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use maelstrom_core::knowledge_index::{
    KnowledgeEntityRecord, KnowledgeRelationshipRecord, KnowledgeRevisionIndex,
};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnowledgeDbBuildSummary {
    pub output: String,
    pub schema: String,
    pub tables: Vec<String>,
    pub relationship_types: usize,
    pub schema_version: i64,
    pub integrity: String,
}

/// Compiles `schema_path` into a fresh SQLite database at `output_path` and verifies
/// foreign keys, integrity, `knowledge_schema` version, and `relationship_types`.
pub fn build_knowledge_db(
    output_path: &Path,
    schema_path: &Path,
) -> Result<KnowledgeDbBuildSummary, String> {
    if !schema_path.is_file() {
        return Err(format!("schema file not found: {}", schema_path.display()));
    }
    let sql = fs::read_to_string(schema_path)
        .map_err(|e| format!("failed to read schema {}: {e}", schema_path.display()))?;
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
        }
    }
    if output_path.exists() {
        fs::remove_file(output_path)
            .map_err(|e| format!("failed to replace {}: {e}", output_path.display()))?;
    }

    let conn = Connection::open(output_path)
        .map_err(|e| format!("sqlite open {}: {e}", output_path.display()))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| format!("sqlite pragma foreign_keys: {e}"))?;
    conn.execute_batch(&sql)
        .map_err(|e| format!("sqlite schema exec: {e}"))?;

    let integrity: String = conn
        .query_row("PRAGMA integrity_check;", [], |row| row.get(0))
        .map_err(|e| format!("sqlite integrity_check: {e}"))?;
    if integrity != "ok" {
        return Err(format!("sqlite integrity_check failed: {integrity}"));
    }

    let schema_version: i64 = conn
        .query_row("SELECT version FROM knowledge_schema LIMIT 1;", [], |row| {
            row.get(0)
        })
        .map_err(|e| format!("sqlite knowledge_schema query: {e}"))?;
    let relationship_types: i64 = conn
        .query_row("SELECT COUNT(*) FROM relationship_types;", [], |row| {
            row.get(0)
        })
        .map_err(|e| format!("sqlite relationship_types query: {e}"))?;

    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name;")
        .map_err(|e| format!("sqlite table list: {e}"))?;
    let tables = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| format!("sqlite table map: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("sqlite table collect: {e}"))?;

    Ok(KnowledgeDbBuildSummary {
        output: output_path.display().to_string(),
        schema: schema_path.display().to_string(),
        tables,
        relationship_types: relationship_types.max(0) as usize,
        schema_version,
        integrity,
    })
}

/// Loads all entities and outgoing relationships for `game_id` from a compiled SQLite
/// knowledge database (`research/game_knowledge_schema.sql`) into an immutable in-memory
/// [`KnowledgeRevisionIndex`] (`PROP-AUTOFILL-RUST-01`, `PROP-KNOWLEDGE-BIND-01`).
///
/// Opens `db_path` strictly read-only (`SQLITE_OPEN_READ_ONLY`). Accepts either bare slugs
/// (`"minecraft"`) or canonical `maelstrom.game.<slug>` IDs.
pub fn build_knowledge_revision_index(
    db_path: &Path,
    game_id: &str,
    pack_revision: &str,
) -> Result<KnowledgeRevisionIndex, String> {
    let trimmed_game = game_id.trim();
    if trimmed_game.is_empty() {
        return Err("game_id must be non-empty".to_string());
    }
    let trimmed_rev = pack_revision.trim();
    if trimmed_rev.is_empty() {
        return Err("pack_revision must be non-empty".to_string());
    }
    if !db_path.is_file() {
        return Err(format!("knowledge database not found: {}", db_path.display()));
    }

    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("sqlite read-only open {}: {e}", db_path.display()))?;
    let qualified_game = if trimmed_game.starts_with("maelstrom.game.") {
        trimmed_game.to_string()
    } else {
        format!("maelstrom.game.{trimmed_game}")
    };

    let mut ent_stmt = conn
        .prepare(
            "SELECT entity_id, domain_id, kind, display_name, identity_note
             FROM entities
             WHERE game_id = ?1 OR game_id = ?2
             ORDER BY entity_id;",
        )
        .map_err(|e| format!("sqlite prepare entities: {e}"))?;
    let entities = ent_stmt
        .query_map([trimmed_game, qualified_game.as_str()], |row| {
            let note: String = row.get(4)?;
            let mut attributes = BTreeMap::new();
            if !note.is_empty() {
                attributes.insert("identity_note".to_string(), note);
            }
            Ok(KnowledgeEntityRecord {
                entity_id: row.get(0)?,
                domain_id: row.get(1)?,
                kind: row.get(2)?,
                display_name: row.get(3)?,
                attributes,
            })
        })
        .map_err(|e| format!("sqlite query entities: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("sqlite collect entities: {e}"))?;

    let mut rel_stmt = conn
        .prepare(
            "SELECT relationship_id, subject_entity_id, type_id, object_entity_id
             FROM relationships
             WHERE game_id = ?1 OR game_id = ?2
             ORDER BY relationship_id;",
        )
        .map_err(|e| format!("sqlite prepare relationships: {e}"))?;
    let relationships = rel_stmt
        .query_map([trimmed_game, qualified_game.as_str()], |row| {
            Ok(KnowledgeRelationshipRecord {
                relationship_id: row.get(0)?,
                subject_entity_id: row.get(1)?,
                relation_type: row.get(2)?,
                object_entity_id: row.get(3)?,
            })
        })
        .map_err(|e| format!("sqlite query relationships: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("sqlite collect relationships: {e}"))?;

    Ok(KnowledgeRevisionIndex::build(
        trimmed_game,
        trimmed_rev,
        entities,
        relationships,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn compiles_repo_game_knowledge_schema_and_builds_revision_index() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let schema = manifest_dir
            .join("..")
            .join("..")
            .join("research")
            .join("game_knowledge_schema.sql");
        let tmp = tempfile::tempdir().expect("tempdir");
        let db_path = tmp.path().join("game_knowledge.db");

        let summary = build_knowledge_db(&db_path, &schema).expect("build knowledge db");
        assert_eq!(summary.integrity, "ok");
        assert_eq!(summary.schema_version, 1);
        assert!(summary.relationship_types >= 7);
        assert!(summary.tables.iter().any(|t| t == "entities"));
        assert!(summary.tables.iter().any(|t| t == "knowledge_schema"));

        let conn = Connection::open(&db_path).expect("open rw");
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO games(game_id, title) VALUES ('maelstrom.game.minecraft', 'Minecraft');
             INSERT INTO domains(game_id, domain_id, title) VALUES ('maelstrom.game.minecraft', 'mobs', 'Mobs');
             INSERT INTO entities(entity_id, game_id, domain_id, kind, display_name)
               VALUES ('maelstrom.entity.creeper', 'maelstrom.game.minecraft', 'mobs', 'enemy', 'Creeper'),
                      ('maelstrom.entity.gunpowder', 'maelstrom.game.minecraft', 'mobs', 'item', 'Gunpowder');
             INSERT INTO relationships(relationship_id, game_id, subject_entity_id, type_id, object_entity_id)
               VALUES ('maelstrom.relationship.creeper_drop', 'maelstrom.game.minecraft',
                       'maelstrom.entity.creeper', 'rewards', 'maelstrom.entity.gunpowder');",
        )
        .expect("seed entities");
        drop(conn);

        let index =
            build_knowledge_revision_index(&db_path, "minecraft", "mc-0.2.0").expect("build index");
        let ent = index.borrow_by_name("creeper").expect("creeper lookup");
        assert_eq!(ent.entity_id, "maelstrom.entity.creeper");
        assert_eq!(index.borrow_outgoing(&ent.entity_id).len(), 1);
    }
}
