//! `knowledge_db`: Native Rust SQLite compiler for `research/game_knowledge_schema.sql`
//! using `rusqlite` (replaces `tools/build_knowledge_db.py` in desktop packaging).

use std::fs;
use std::path::Path;

use rusqlite::Connection;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn compiles_repo_game_knowledge_schema_with_integrity_ok() {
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
    }
}
