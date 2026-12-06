//! `knowledge_db`: Native Rust SQLite compiler for `research/game_knowledge_schema.sql`
//! using `rusqlite` (replaces `tools/build_knowledge_db.py` in desktop packaging).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.knowledge.compile-query",
        inputs: &["schema-and-research", "query"],
        outputs: &["knowledge-db", "query-results"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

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

/// Loads entities and relationships for `game_id` from SQLite and derives a deterministic
/// `rev-<12hex>` SHA-256 revision tag when `pack_revision` is `None` or blank
/// (`tools/game_knowledge_index.py::build_revision_index` parity).
pub fn build_knowledge_revision_index_auto(
    db_path: &Path,
    game_id: &str,
    pack_revision: Option<&str>,
) -> Result<KnowledgeRevisionIndex, String> {
    if let Some(explicit) = pack_revision.map(str::trim).filter(|s| !s.is_empty()) {
        return build_knowledge_revision_index(db_path, game_id, explicit);
    }
    let idx = build_knowledge_revision_index(db_path, game_id, "__pending__")?;
    let mut canonical = Vec::new();
    for ent in idx.entities_by_id.values() {
        let note = ent
            .attributes
            .get("identity_note")
            .map(String::as_str)
            .unwrap_or("");
        let line = serde_json::json!({
            "display_name": ent.display_name,
            "domain_id": ent.domain_id,
            "entity_id": ent.entity_id,
            "game_id": game_id.trim(),
            "identity_note": note,
            "kind": ent.kind,
        })
        .to_string();
        canonical.extend_from_slice(line.as_bytes());
    }
    for rels in idx.outgoing_edges.values() {
        for rel in rels {
            let line = serde_json::json!({
                "object_entity_id": rel.object_entity_id,
                "relationship_id": rel.relationship_id,
                "subject_entity_id": rel.subject_entity_id,
                "type_id": rel.relation_type,
            })
            .to_string();
            canonical.extend_from_slice(line.as_bytes());
        }
    }
    let full_sha = maelstrom_core::virtual_patch::sha256_hex(&canonical);
    let derived_rev = format!("rev-{}", &full_sha[..12]);
    build_knowledge_revision_index(db_path, game_id, &derived_rev)
}

/// Valid entity kinds enforced by `research/game_knowledge_schema.sql` and
/// `tools/game_knowledge_query.py`.
const KNOWLEDGE_ENTITY_KINDS: &[&str] = &[
    "quest", "area", "route", "spell", "enemy", "item", "pet", "minigame", "npc", "mechanic",
    "resource", "other",
];

/// Valid claim uncertainty levels enforced by `research/game_knowledge_schema.sql` and
/// `tools/game_knowledge_query.py`.
const KNOWLEDGE_UNCERTAINTIES: &[&str] = &[
    "unknown",
    "tentative",
    "documented",
    "corroborated",
    "disputed",
];

/// Read-only query parameters for [`query_knowledge_db`] matching `tools/game_knowledge_query.py`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeQueryRequest {
    /// Subcommand: `"entities"`, `"claims"`, or `"search"`.
    pub command: String,
    /// Optional entity kind filter (used by `"entities"`).
    pub kind: Option<String>,
    /// Optional claim uncertainty filter (used by `"claims"` / `"search"`).
    pub uncertainty: Option<String>,
    /// Optional SQLite `LIKE` containment filter: ASCII case-insensitive, and `%` or `_` in the
    /// text act as wildcards.
    pub text: Option<String>,
    /// Optional exact `entity_id` filter.
    pub entity_id: Option<String>,
    /// Maximum rows returned (default `50`).
    pub limit: usize,
}

impl Default for KnowledgeQueryRequest {
    fn default() -> Self {
        Self {
            command: String::from("entities"),
            kind: None,
            uncertainty: None,
            text: None,
            entity_id: None,
            limit: 50,
        }
    }
}

/// Reads the words after `--query-knowledge-db`: `<BUNDLE> <COMMAND> [--flag <value>]...`.
///
/// An unknown word or a flag without a value is refused, because dropping a misspelled filter would
/// return unfiltered claims. A repeated flag keeps its last value, as in the Python tool.
pub fn parse_knowledge_query_args(
    words: &[String],
) -> Result<(PathBuf, KnowledgeQueryRequest), String> {
    let [bundle, command, flags @ ..] = words else {
        return Err(String::from(
            "--query-knowledge-db requires <BUNDLE> <entities|claims|search>",
        ));
    };
    let mut request = KnowledgeQueryRequest {
        command: command.clone(),
        ..Default::default()
    };
    let mut rest = flags.iter();
    while let Some(flag) = rest.next() {
        let mut value = || {
            rest.next()
                .filter(|value| !value.starts_with("--"))
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag.as_str() {
            "--kind" => request.kind = Some(value()?),
            "--uncertainty" => request.uncertainty = Some(value()?),
            "--entity-id" => request.entity_id = Some(value()?),
            "--text" => request.text = Some(value()?),
            "--limit" => {
                request.limit = value()?
                    .parse()
                    .map_err(|_| String::from("--limit must be a non-negative integer"))?;
            }
            other => return Err(format!("unknown query argument: {other}")),
        }
    }
    Ok((PathBuf::from(bundle), request))
}

/// Entity row returned by [`query_knowledge_db`] for `"entities"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnowledgeEntitySummary {
    pub entity_id: String,
    pub domain_id: String,
    pub kind: String,
    pub display_name: String,
    pub identity_note: String,
}

/// Provenance-joined claim row returned by [`query_knowledge_db`] for `"claims"` / `"search"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnowledgeClaimSummary {
    pub claim_id: String,
    pub entity_id: Option<String>,
    pub statement: String,
    pub uncertainty: String,
    pub realm: String,
    pub authored_by: String,
    pub source_sha256: Option<String>,
}

/// Structured read-only response emitted by [`query_knowledge_db`], matching the JSON schema of
/// `tools/game_knowledge_query.py`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnowledgeQueryResponse {
    pub command: String,
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entities: Option<Vec<KnowledgeEntitySummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claims: Option<Vec<KnowledgeClaimSummary>>,
}

/// Executes a read-only query (`entities`, `claims`, or `search`) over an offline SQLite
/// knowledge database (`research/game_knowledge_schema.sql`), matching the contract of
/// `tools/game_knowledge_query.py`.
///
/// Opens `bundle_path` strictly read-only (`SQLITE_OPEN_READ_ONLY`), never mutates the file, and
/// fails closed on unknown commands, kinds, uncertainties, or missing bundles.
pub fn query_knowledge_db(
    bundle_path: &Path,
    request: &KnowledgeQueryRequest,
) -> Result<KnowledgeQueryResponse, String> {
    if !matches!(request.command.as_str(), "entities" | "claims" | "search") {
        return Err(format!("unknown query command: {}", request.command));
    }
    if let Some(ref kind) = request.kind {
        if !kind.is_empty() && !KNOWLEDGE_ENTITY_KINDS.contains(&kind.as_str()) {
            return Err("unknown entity kind".to_string());
        }
    }
    if let Some(ref unc) = request.uncertainty {
        if !unc.is_empty() && !KNOWLEDGE_UNCERTAINTIES.contains(&unc.as_str()) {
            return Err("unknown uncertainty".to_string());
        }
    }
    if !bundle_path.is_file() {
        return Err("knowledge bundle not found".to_string());
    }
    let limit_i64 = i64::try_from(request.limit).map_err(|_| "limit exceeds i64".to_string())?;

    let conn = Connection::open_with_flags(bundle_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("sqlite read-only open {}: {e}", bundle_path.display()))?;

    if request.command == "entities" {
        let mut sql = String::from(
            "SELECT entity_id, domain_id, kind, display_name, identity_note FROM entities WHERE 1=1",
        );
        let mut owned_params: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(ref kind) = request.kind {
            if !kind.is_empty() {
                sql.push_str(" AND kind=?");
                owned_params.push(rusqlite::types::Value::Text(kind.clone()));
            }
        }
        if let Some(ref eid) = request.entity_id {
            if !eid.is_empty() {
                sql.push_str(" AND entity_id=?");
                owned_params.push(rusqlite::types::Value::Text(eid.clone()));
            }
        }
        if let Some(ref text) = request.text {
            if !text.is_empty() {
                sql.push_str(" AND (display_name LIKE ? OR identity_note LIKE ?)");
                let pattern = format!("%{text}%");
                owned_params.push(rusqlite::types::Value::Text(pattern.clone()));
                owned_params.push(rusqlite::types::Value::Text(pattern));
            }
        }
        sql.push_str(" ORDER BY entity_id LIMIT ?");
        owned_params.push(rusqlite::types::Value::Integer(limit_i64));

        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("sqlite prepare entities query: {e}"))?;
        let entities = stmt
            .query_map(rusqlite::params_from_iter(owned_params.iter()), |row| {
                Ok(KnowledgeEntitySummary {
                    entity_id: row.get(0)?,
                    domain_id: row.get(1)?,
                    kind: row.get(2)?,
                    display_name: row.get(3)?,
                    identity_note: row.get(4)?,
                })
            })
            .map_err(|e| format!("sqlite query entities: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("sqlite collect entities: {e}"))?;

        return Ok(KnowledgeQueryResponse {
            command: request.command.clone(),
            count: entities.len(),
            entities: Some(entities),
            claims: None,
        });
    }

    // Join the primary source revision for provenance without exposing its locator as fact.
    let mut sql = String::from(
        "SELECT c.claim_id, ser.entity_id, c.statement, c.uncertainty, c.realm, \
         c.authored_by, sr.content_sha256 \
         FROM claims c \
         JOIN claim_series ser ON ser.series_id=c.series_id \
         JOIN source_revisions sr ON sr.source_revision_id=c.primary_source_revision_id \
         WHERE 1=1",
    );
    let mut owned_params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(ref unc) = request.uncertainty {
        if !unc.is_empty() {
            sql.push_str(" AND c.uncertainty=?");
            owned_params.push(rusqlite::types::Value::Text(unc.clone()));
        }
    }
    if let Some(ref eid) = request.entity_id {
        if !eid.is_empty() {
            sql.push_str(" AND ser.entity_id=?");
            owned_params.push(rusqlite::types::Value::Text(eid.clone()));
        }
    }
    if let Some(ref text) = request.text {
        if !text.is_empty() {
            sql.push_str(" AND c.statement LIKE ?");
            owned_params.push(rusqlite::types::Value::Text(format!("%{text}%")));
        }
    }
    sql.push_str(" ORDER BY c.claim_id LIMIT ?");
    owned_params.push(rusqlite::types::Value::Integer(limit_i64));

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("sqlite prepare claims query: {e}"))?;
    let claims = stmt
        .query_map(rusqlite::params_from_iter(owned_params.iter()), |row| {
            Ok(KnowledgeClaimSummary {
                claim_id: row.get(0)?,
                entity_id: row.get(1)?,
                statement: row.get(2)?,
                uncertainty: row.get(3)?,
                realm: row.get(4)?,
                authored_by: row.get(5)?,
                source_sha256: row.get(6)?,
            })
        })
        .map_err(|e| format!("sqlite query claims: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("sqlite collect claims: {e}"))?;

    Ok(KnowledgeQueryResponse {
        command: request.command.clone(),
        count: claims.len(),
        entities: None,
        claims: Some(claims),
    })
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

    #[test]
    fn query_arguments_are_never_silently_dropped() {
        let words = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        let (bundle, request) = parse_knowledge_query_args(&words(
            "k.db claims --uncertainty disputed --limit 3 --limit 7",
        ))
        .expect("parse");
        assert_eq!(bundle, PathBuf::from("k.db"));
        assert_eq!(
            (
                request.command.as_str(),
                request.uncertainty.as_deref(),
                request.limit
            ),
            ("claims", Some("disputed"), 7)
        );
        for bad in [
            "k.db",
            "k.db claims --uncertanty disputed",
            "k.db claims --uncertainty",
            "k.db claims --text --limit 3",
            "k.db claims --kind=spell",
            "k.db claims disputed",
            "k.db claims --limit -1",
        ] {
            assert!(parse_knowledge_query_args(&words(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn query_knowledge_db_matches_python_contract_and_fails_closed() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let schema = manifest_dir
            .join("..")
            .join("..")
            .join("research")
            .join("game_knowledge_schema.sql");
        let tmp = tempfile::tempdir().expect("tempdir");
        let db_path = tmp.path().join("game_knowledge.db");
        build_knowledge_db(&db_path, &schema).expect("build db");

        let sha = "a".repeat(64);
        let conn = Connection::open(&db_path).expect("open rw");
        conn.execute_batch(&format!(
            "PRAGMA foreign_keys = ON;
             INSERT INTO games(game_id, title) VALUES ('maelstrom.game.w101', 'Wizard101');
             INSERT INTO domains(game_id, domain_id, title) VALUES ('maelstrom.game.w101', 'quests', 'Quests');
             INSERT INTO entities(entity_id, game_id, domain_id, kind, display_name, identity_note)
               VALUES ('maelstrom.entity.unicorn_way', 'maelstrom.game.w101', 'quests', 'area', 'Unicorn Way', 'Wizard City street'),
                      ('maelstrom.entity.fire_cat', 'maelstrom.game.w101', 'quests', 'spell', 'Fire Cat', '1-pip fire spell');
             INSERT INTO sources(source_id, kind, locator)
               VALUES ('maelstrom.source.doc1', 'repository', 'docs/test.md');
             INSERT INTO source_revisions(source_revision_id, source_id, revision_no, title, retrieved_on, retrieved_timezone, content_sha256)
               VALUES ('maelstrom.source-revision.doc1.r1', 'maelstrom.source.doc1', 1, 'Test Doc', '2026-12-03', 'UTC', '{sha}');
             INSERT INTO claim_series(series_id, game_id, entity_id, predicate)
               VALUES ('maelstrom.assertion.fire_cat_cost', 'maelstrom.game.w101', 'maelstrom.entity.fire_cat', 'pip_cost');
             INSERT INTO claims(claim_id, series_id, game_id, revision_no, statement, value_kind, value_number, uncertainty, realm, authored_by, primary_source_revision_id)
               VALUES ('maelstrom.claim.fire_cat_cost.r1', 'maelstrom.assertion.fire_cat_cost', 'maelstrom.game.w101', 1, 'Fire Cat costs 1 pip.', 'number', 1, 'documented', 'live', 'tool', 'maelstrom.source-revision.doc1.r1');"
        ))
        .expect("seed query fixture");
        drop(conn);

        let before_bytes = fs::read(&db_path).expect("bytes before query");

        // 1. Entities query with kind + text filter.
        let ent_res = query_knowledge_db(
            &db_path,
            &KnowledgeQueryRequest {
                command: "entities".into(),
                kind: Some("spell".into()),
                text: Some("Fire".into()),
                ..Default::default()
            },
        )
        .expect("entities query");
        assert_eq!(ent_res.command, "entities");
        assert_eq!(ent_res.count, 1);
        assert!(ent_res.claims.is_none());
        let ents = ent_res.entities.as_ref().expect("entities vec");
        assert_eq!(ents[0].entity_id, "maelstrom.entity.fire_cat");
        assert_eq!(ents[0].identity_note, "1-pip fire spell");

        // 2. Claims / search query joins source_sha256 without exposing locator.
        let clm_res = query_knowledge_db(
            &db_path,
            &KnowledgeQueryRequest {
                command: "search".into(),
                uncertainty: Some("documented".into()),
                entity_id: Some("maelstrom.entity.fire_cat".into()),
                text: Some("1 pip".into()),
                limit: 10,
                ..Default::default()
            },
        )
        .expect("claims query");
        assert_eq!(clm_res.command, "search");
        assert_eq!(clm_res.count, 1);
        assert!(clm_res.entities.is_none());
        let claims = clm_res.claims.as_ref().expect("claims vec");
        assert_eq!(claims[0].claim_id, "maelstrom.claim.fire_cat_cost.r1");
        assert_eq!(
            claims[0].entity_id.as_deref(),
            Some("maelstrom.entity.fire_cat")
        );
        assert_eq!(claims[0].source_sha256.as_deref(), Some(sha.as_str()));

        // 3. Fail-closed negatives: unknown command/kind/uncertainty and missing bundle.
        assert!(query_knowledge_db(
            &db_path,
            &KnowledgeQueryRequest {
                command: "drop".into(),
                ..Default::default()
            }
        )
        .is_err());
        assert!(query_knowledge_db(
            &db_path,
            &KnowledgeQueryRequest {
                kind: Some("invalid-kind".into()),
                ..Default::default()
            }
        )
        .is_err());
        assert!(query_knowledge_db(
            &db_path,
            &KnowledgeQueryRequest {
                command: "claims".into(),
                uncertainty: Some("proven".into()),
                ..Default::default()
            }
        )
        .is_err());
        assert!(query_knowledge_db(
            &tmp.path().join("missing.db"),
            &KnowledgeQueryRequest::default()
        )
        .is_err());

        // Read-only guarantee: DB bytes are unchanged.
        assert_eq!(fs::read(&db_path).expect("bytes after query"), before_bytes);
    }

    #[test]
    fn build_revision_index_auto_matches_python_oracle_parity_fixture() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let schema = manifest_dir
            .join("..")
            .join("..")
            .join("research")
            .join("game_knowledge_schema.sql");
        let tmp = tempfile::tempdir().expect("tempdir");
        let db_path = tmp.path().join("knowledge.sqlite");
        build_knowledge_db(&db_path, &schema).expect("build db");

        let conn = Connection::open(&db_path).expect("open rw");
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO games(game_id, title) VALUES ('maelstrom.game.w101', 'Wizard101');
             INSERT INTO domains(game_id, domain_id, title) VALUES ('maelstrom.game.w101', 'combat', 'Combat');
             INSERT INTO entities(entity_id, game_id, domain_id, kind, display_name)
               VALUES ('maelstrom.entity.spell.power_link', 'maelstrom.game.w101', 'combat', 'spell', 'Power Link'),
                      ('maelstrom.entity.enemy.twoface', 'maelstrom.game.w101', 'combat', 'enemy', 'Twoface');
             INSERT INTO relationships(relationship_id, game_id, subject_entity_id, type_id, object_entity_id)
               VALUES ('maelstrom.relationship.1', 'maelstrom.game.w101', 'maelstrom.entity.spell.power_link', 'uses', 'maelstrom.entity.enemy.twoface');",
        )
        .expect("seed index parity");
        drop(conn);

        let idx = build_knowledge_revision_index_auto(&db_path, "maelstrom.game.w101", None)
            .expect("build auto index");
        assert!(
            idx.pack_revision.starts_with("rev-") && idx.pack_revision.len() == 16,
            "got: {}",
            idx.pack_revision
        );
        let idx_repeat = build_knowledge_revision_index_auto(&db_path, "maelstrom.game.w101", None)
            .expect("repeat auto index");
        assert_eq!(idx.pack_revision, idx_repeat.pack_revision);

        let by_name = idx
            .borrow_by_name("  power link ")
            .expect("case-insensitive trimmed lookup");
        assert_eq!(by_name.entity_id, "maelstrom.entity.spell.power_link");
        assert_eq!(by_name.kind, "spell");

        let outgoing = idx.borrow_outgoing("maelstrom.entity.spell.power_link");
        assert_eq!(outgoing.len(), 1);
        assert_eq!(outgoing[0].relation_type, "uses");
        assert_eq!(
            outgoing[0].object_entity_id,
            "maelstrom.entity.enemy.twoface"
        );
    }
}
