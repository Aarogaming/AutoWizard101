//! `knowledge_db`: Native Rust SQLite compiler for `research/game_knowledge_schema.sql`
//! using `rusqlite` (replaces `tools/build_knowledge_db.py` in desktop packaging).

use std::collections::hash_map::RandomState;
use std::collections::BTreeMap;
use std::fs;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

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

/// Removes a staged temporary SQLite database (and any SQLite rollback/WAL sidecars) unless
/// disarmed after atomic replacement succeeds.
struct StagedDbGuard {
    path: PathBuf,
    armed: bool,
}

impl StagedDbGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagedDbGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let _ = fs::remove_file(&self.path);
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut sidecar = self.path.as_os_str().to_os_string();
            sidecar.push(suffix);
            let _ = fs::remove_file(PathBuf::from(sidecar));
        }
    }
}

/// Atomically replaces `dst` with `src` in the same directory so an existing database at `dst`
/// is never deleted or partially overwritten on failure.
fn replace_file_atomically(src: &Path, dst: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };

        let src_wide: Vec<u16> = src
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dst_wide: Vec<u16> = dst
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Both `src_wide` and `dst_wide` are NUL-terminated UTF-16 buffers valid for the
        // duration of the `MoveFileExW` call; flags request atomic replacement + write-through.
        unsafe {
            MoveFileExW(
                PCWSTR(src_wide.as_ptr()),
                PCWSTR(dst_wide.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|e| format!("atomic replace {} -> {}: {e}", src.display(), dst.display()))
    }
    #[cfg(not(windows))]
    {
        fs::rename(src, dst)
            .map_err(|e| format!("atomic replace {} -> {}: {e}", src.display(), dst.display()))
    }
}

/// Compiles `schema_path` into a staged temporary SQLite database in `output_path`'s directory,
/// verifies foreign keys (`PRAGMA foreign_key_check`), integrity (`PRAGMA integrity_check`),
/// `knowledge_schema` version, and `relationship_types`, and only then atomically replaces
/// `output_path`. Any error leaves an existing file at `output_path` completely untouched.
pub fn build_knowledge_db(
    output_path: &Path,
    schema_path: &Path,
) -> Result<KnowledgeDbBuildSummary, String> {
    if !schema_path.is_file() {
        return Err(format!("schema file not found: {}", schema_path.display()));
    }
    let sql = fs::read_to_string(schema_path)
        .map_err(|e| format!("failed to read schema {}: {e}", schema_path.display()))?;
    let parent_dir = match output_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
            parent
        }
        _ => Path::new("."),
    };

    let nonce = RandomState::new().hash_one((std::process::id(), output_path.as_os_str()));
    let file_stem = output_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("knowledge.db");
    let tmp_path = parent_dir.join(format!(
        ".{file_stem}.{}.{nonce:016x}.tmp",
        std::process::id()
    ));
    let mut staged_guard = StagedDbGuard::new(tmp_path.clone());

    let (tables, relationship_types, schema_version, integrity) = {
        let conn = Connection::open(&tmp_path)
            .map_err(|e| format!("sqlite open {}: {e}", tmp_path.display()))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|e| format!("sqlite pragma foreign_keys: {e}"))?;
        conn.execute_batch(&sql)
            .map_err(|e| format!("sqlite schema exec: {e}"))?;

        let mut integrity_stmt = conn
            .prepare("PRAGMA integrity_check;")
            .map_err(|e| format!("sqlite integrity_check prepare: {e}"))?;
        let integrity_rows = integrity_stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("sqlite integrity_check query: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("sqlite integrity_check collect: {e}"))?;
        drop(integrity_stmt);
        if integrity_rows.len() != 1 || integrity_rows[0] != "ok" {
            return Err(format!(
                "sqlite integrity_check failed: {}",
                integrity_rows.join("; ")
            ));
        }
        let integrity = integrity_rows.into_iter().next().unwrap_or_default();

        let mut fk_stmt = conn
            .prepare("PRAGMA foreign_key_check;")
            .map_err(|e| format!("sqlite foreign_key_check prepare: {e}"))?;
        let fk_violations = fk_stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("sqlite foreign_key_check query: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("sqlite foreign_key_check collect: {e}"))?;
        drop(fk_stmt);
        if !fk_violations.is_empty() {
            return Err(format!(
                "sqlite foreign_key_check failed ({} violation(s)): {}",
                fk_violations.len(),
                fk_violations.join(", ")
            ));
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
        drop(stmt);

        conn.close()
            .map_err(|(_, e)| format!("sqlite close {}: {e}", tmp_path.display()))?;
        (tables, relationship_types, schema_version, integrity)
    };

    {
        let staged_file = fs::OpenOptions::new()
            .write(true)
            .open(&tmp_path)
            .map_err(|e| format!("open staged {} for sync: {e}", tmp_path.display()))?;
        staged_file
            .sync_all()
            .map_err(|e| format!("sync staged {}: {e}", tmp_path.display()))?;
    }

    replace_file_atomically(&tmp_path, output_path)?;
    staged_guard.disarm();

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
        return Err(format!(
            "knowledge database not found: {}",
            db_path.display()
        ));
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

    #[test]
    fn failed_build_preserves_existing_db_byte_for_byte_and_cleans_staged_temp() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let valid_schema = manifest_dir
            .join("..")
            .join("..")
            .join("research")
            .join("game_knowledge_schema.sql");
        let tmp = tempfile::tempdir().expect("tempdir");
        let db_path = tmp.path().join("game_knowledge.db");

        // 1. Build a valid initial DB and snapshot its exact bytes.
        let initial = build_knowledge_db(&db_path, &valid_schema).expect("initial build");
        assert_eq!(initial.integrity, "ok");
        let original_bytes = fs::read(&db_path).expect("read original db");

        // 2. Malformed SQL must fail AND preserve the existing DB byte-for-byte with zero temp leftovers.
        let bad_sql = tmp.path().join("bad_schema.sql");
        fs::write(&bad_sql, "CREATE TABLE ok(id INT); THIS IS NOT VALID SQL;").expect("write bad");
        let err = build_knowledge_db(&db_path, &bad_sql).expect_err("malformed SQL must fail");
        assert!(err.contains("sqlite schema exec"), "{err}");
        assert_eq!(
            fs::read(&db_path).expect("read after malformed"),
            original_bytes,
            "malformed SQL must not damage existing DB"
        );

        // 3. Valid SQL missing `knowledge_schema` must fail validation AND preserve original DB.
        let incomplete_sql = tmp.path().join("incomplete_schema.sql");
        fs::write(&incomplete_sql, "CREATE TABLE other(id INT);").expect("write incomplete");
        assert!(build_knowledge_db(&db_path, &incomplete_sql).is_err());
        assert_eq!(
            fs::read(&db_path).expect("read after incomplete"),
            original_bytes
        );

        // 4. Foreign-key violation (even if pragma was toggled inside SQL) must fail `foreign_key_check`
        //    AND preserve original DB.
        let fk_bad_sql = tmp.path().join("fk_bad.sql");
        fs::write(
            &fk_bad_sql,
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE knowledge_schema(version INTEGER NOT NULL);
             INSERT INTO knowledge_schema VALUES (1);
             CREATE TABLE relationship_types(type_id TEXT PRIMARY KEY);
             INSERT INTO relationship_types VALUES ('uses');
             CREATE TABLE child(parent_id TEXT REFERENCES relationship_types(type_id));
             INSERT INTO child VALUES ('missing_parent');",
        )
        .expect("write fk bad");
        let fk_err = build_knowledge_db(&db_path, &fk_bad_sql).expect_err("fk check must fail");
        assert!(fk_err.contains("foreign_key_check"), "{fk_err}");
        assert_eq!(
            fs::read(&db_path).expect("read after fk violation"),
            original_bytes
        );

        // 5. Missing schema path also preserves original DB.
        assert!(build_knowledge_db(&db_path, &tmp.path().join("missing.sql")).is_err());
        assert_eq!(
            fs::read(&db_path).expect("read after missing"),
            original_bytes
        );

        // 6. Verify no staged `.tmp` files remain in the output directory, and rebuilding with
        //    the valid schema cleanly replaces the existing file.
        let leftovers: Vec<String> = fs::read_dir(tmp.path())
            .expect("readdir")
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftover tmp files: {leftovers:?}");

        let rebuilt = build_knowledge_db(&db_path, &valid_schema).expect("atomic rebuild");
        assert_eq!(rebuilt.integrity, "ok");
        assert_eq!(rebuilt.schema_version, 1);
        let leftovers_after: Vec<String> = fs::read_dir(tmp.path())
            .expect("readdir")
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(
            leftovers_after.is_empty(),
            "leftover tmp files after rebuild: {leftovers_after:?}"
        );
    }
}
