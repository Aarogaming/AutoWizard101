//! Durable read model of accepted Context observations for the resident Rust pipe.
//! The read-only sibling pipe ends in "-observations". Coach/HUD use latest,
//! recorder uses since with its last committed cursor. Receipts are observe-only.
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;

pub(super) struct Store {
    conn: Connection,
    epoch: i64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS frames(seq INTEGER PRIMARY KEY, epoch INTEGER NOT NULL, scope TEXT NOT NULL, oid TEXT NOT NULL, body TEXT NOT NULL, UNIQUE(scope,oid));
            CREATE TABLE IF NOT EXISTS epochs(id INTEGER PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS waits(id TEXT PRIMARY KEY,scope TEXT NOT NULL,label TEXT NOT NULL,done_seq INTEGER REFERENCES frames(seq));").map_err(|e|e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let initialized:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ingest_marks')",[],|r|r.get(0)).map_err(|e|e.to_string())?;
        if !initialized {
            tx.execute_batch("CREATE TABLE ingest_marks(target TEXT PRIMARY KEY, stamp BLOB NOT NULL, identity TEXT NOT NULL);").map_err(|e|e.to_string())?;
            // Upgrade pre-checkpoint recorders once. Use the highest accepted timestamp,
            // including when historical buggy hosts appended an older record after a restart.
            let mut q=tx.prepare("SELECT json_extract(body,'$.context.observation_identity') FROM frames ORDER BY seq").map_err(|e|e.to_string())?;
            let rows = q
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            for row in rows {
                let id = serde_json::from_str(&row.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                save_mark(&tx, &id)?;
            }
        }
        tx.execute("INSERT INTO epochs DEFAULT VALUES", [])
            .map_err(|e| e.to_string())?;
        let epoch = tx.last_insert_rowid();
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Self { conn, epoch })
    }
    pub fn restore_marks(
        &self,
        store: &mut maelstrom_core::data_service::CategorizedDataStore,
    ) -> Result<(), String> {
        let mut q = self
            .conn
            .prepare("SELECT identity FROM ingest_marks ORDER BY stamp DESC, target")
            .map_err(|e| e.to_string())?;
        let rows = q
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for row in rows {
            store.restore_ingest_watermark(
                &serde_json::from_str(&row.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            )?;
        }
        Ok(())
    }

    pub fn arm(&self, req: &Value) -> Result<Value, String> {
        let id = req["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("missing card id")?;
        let label = req["label"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("missing label")?;
        let scope = scope(&req["source"])?;
        self.conn
            .execute(
                "INSERT OR IGNORE INTO waits(id,scope,label) VALUES(?1,?2,?3)",
                params![id, scope, label],
            )
            .map_err(|e| e.to_string())?;
        let (s, l, done): (String, String, Option<i64>) = self
            .conn
            .query_row(
                "SELECT scope,label,done_seq FROM waits WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| e.to_string())?;
        if s != scope || l != label {
            return Err("card id already bound to another predicate".into());
        }
        Ok(json!({"ok":true,"id":id,"completed_seq":done}))
    }
    pub fn publish(&mut self, body: Value) -> Result<(), String> {
        let c = &body["context"];
        let i = &c["observation_identity"];
        if i.is_null() {
            return Ok(());
        }
        let scope = scope(i)?;
        let oid = i["observation_id"]
            .as_str()
            .ok_or("missing observation id")?;
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        let inserted = tx
            .execute(
                "INSERT OR IGNORE INTO frames(epoch,scope,oid,body) VALUES(?1,?2,?3,?4)",
                params![self.epoch, scope, oid, body.to_string()],
            )
            .map_err(|e| e.to_string())?;
        if inserted == 1 && i["provider_present"] == true {
            if let Some(label) = c["active_ui_prompt"].as_str() {
                tx.execute(
                    "UPDATE waits SET done_seq=?1 WHERE done_seq IS NULL AND scope=?2 AND label=?3",
                    params![tx.last_insert_rowid(), scope, label],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        save_mark(&tx, i)?;
        tx.commit().map_err(|e| e.to_string())
    }
}
fn save_mark(tx: &rusqlite::Transaction<'_>, id: &Value) -> Result<(), String> {
    let stamp = id["captured_ms"]
        .as_u64()
        .ok_or("missing capture timestamp")?
        .to_be_bytes();
    let target = json!([id["game_id"], id["target_pid"], id["target_hwnd"]]).to_string();
    tx.execute("INSERT INTO ingest_marks VALUES(?1,?2,?3) ON CONFLICT(target) DO UPDATE SET stamp=excluded.stamp,identity=excluded.identity WHERE excluded.stamp>ingest_marks.stamp",params![target,stamp.as_slice(),id.to_string()]).map_err(|e|e.to_string())?;
    Ok(())
}

fn scope(i: &Value) -> Result<String, String> {
    for key in ["game_id", "provider_id"] {
        if i[key].as_str().is_none_or(str::is_empty) {
            return Err(format!("missing {key}"));
        }
    }
    Ok(json!([
        i["game_id"],
        i["provider_id"],
        i["target_pid"],
        i["target_hwnd"]
    ])
    .to_string())
}
pub(super) fn read(db: &Connection, req: &Value) -> Result<Value, String> {
    match req["command"].as_str() {
        Some("latest") => {
            let s = scope(&req["source"])?;
            let row=db.query_row("SELECT seq,body FROM frames WHERE epoch=(SELECT MAX(id) FROM epochs) AND scope=?1 ORDER BY seq DESC LIMIT 1",[s],decode).optional().map_err(|e|e.to_string())?;
            Ok(json!({"ok":true,"latest":row}))
        }
        Some("since") => {
            let after = req["after"]
                .as_i64()
                .filter(|v| *v >= 0)
                .ok_or("missing or invalid cursor")?;
            let mut q = db
                .prepare("SELECT seq,body FROM frames WHERE seq>?1 ORDER BY seq LIMIT 8")
                .map_err(|e| e.to_string())?;
            let rows = q
                .query_map([after], decode)
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            Ok(json!({"ok":true,"records":rows}))
        }
        _ => Err("expected latest or since".into()),
    }
}
fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let seq: i64 = row.get(0)?;
    let raw: String = row.get(1)?;
    let snapshot: Value = serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(json!({"seq":seq,"snapshot":snapshot}))
}
