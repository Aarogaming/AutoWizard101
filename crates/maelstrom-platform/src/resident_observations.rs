//! Durable read model of accepted Context, Resources, Actions, and Governance updates for the
//! resident Rust pipe (`E-017c`).
//!
//! The read-only sibling pipe ends in `"-observations"`.
//! - `latest` / `since` read Context-identified `frames` (preserving `ingest_marks` watermarks and
//!   `observe-label-once` waits).
//! - `topics-latest` / `topics-since` read per-domain `topic_events` (`context`, `resources`,
//!   `actions`, `governance`) seeded past initial boot defaults so unobserved defaults are never
//!   surfaced as live observations. Receipts are observe-only.
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;

const OBSERVED_TOPICS: [&str; 4] = ["context", "resources", "actions", "governance"];

pub(super) struct Store {
    conn: Connection,
    epoch: i64,
    /// Highest `revision` already observed per topic in `OBSERVED_TOPICS` order so only genuine
    /// domain changes (never initial boot defaults or unchanged companion domains) are appended to
    /// `topic_events`.
    last_revisions: [u64; 4],
    /// Whether the current epoch has an active live (identified, non-replay) `context` in
    /// `topic_events`. When `true` and a cleared or replayed context arrives, a withdrawal event
    /// (`payload = null`) is appended so `topics-latest` stops serving the superseded context.
    context_live_in_epoch: bool,
}

fn context_is_live(context: &Value) -> bool {
    !context["observation_identity"].is_null() && context["replay_namespace"].is_null()
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS frames(seq INTEGER PRIMARY KEY, epoch INTEGER NOT NULL, scope TEXT NOT NULL, oid TEXT NOT NULL, body TEXT NOT NULL, UNIQUE(scope,oid));
            CREATE TABLE IF NOT EXISTS epochs(id INTEGER PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS waits(id TEXT PRIMARY KEY,scope TEXT NOT NULL,label TEXT NOT NULL,done_seq INTEGER REFERENCES frames(seq));
            CREATE TABLE IF NOT EXISTS topic_events(seq INTEGER PRIMARY KEY, epoch INTEGER NOT NULL, store_seq INTEGER NOT NULL, topic TEXT NOT NULL, revision INTEGER NOT NULL, body TEXT NOT NULL, UNIQUE(epoch, topic, revision));").map_err(|e|e.to_string())?;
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
        Ok(Self {
            conn,
            epoch,
            last_revisions: [0; 4],
            context_live_in_epoch: false,
        })
    }

    /// Seeds baseline per-domain revisions from the initial `subscribe_topics` snapshot without
    /// persisting boot defaults into `topic_events` (fails closed against unobserved defaults).
    pub fn seed_revisions(&mut self, initial: &Value) {
        for (idx, topic) in OBSERVED_TOPICS.iter().enumerate() {
            if let Some(rev) = initial[topic]["revision"].as_u64() {
                self.last_revisions[idx] = self.last_revisions[idx].max(rev);
            }
        }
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
    pub fn publish(&mut self, mut body: Value) -> Result<(), String> {
        if let Some(resources) = body.get_mut("resources") {
            crate::data_server::omit_unobserved_resource_fields(resources)?;
        }
        let c = &body["context"];
        let i = &c["observation_identity"];
        let live_context = context_is_live(c);
        let frame_key = if live_context {
            let scope_str = scope(i)?;
            let oid = i["observation_id"]
                .as_str()
                .ok_or("missing observation id")?
                .to_string();
            Some((scope_str, oid))
        } else {
            None
        };

        let store_seq = body["sequence"].as_u64().unwrap_or(0) as i64;
        let mut pending_topics: Vec<(usize, &str, u64, String)> = Vec::new();
        let mut next_context_live = self.context_live_in_epoch;
        for (idx, &topic) in OBSERVED_TOPICS.iter().enumerate() {
            let payload = &body[topic];
            if !payload.is_object() {
                continue;
            }
            let Some(rev) = payload["revision"].as_u64() else {
                continue;
            };
            if rev <= self.last_revisions[idx] {
                continue;
            }
            if topic == "context" {
                if live_context {
                    pending_topics.push((idx, topic, rev, payload.to_string()));
                    next_context_live = true;
                } else if self.context_live_in_epoch {
                    // A cleared or replayed context withdraws the live context it replaced (`P-22`).
                    pending_topics.push((idx, topic, rev, "null".to_string()));
                    next_context_live = false;
                } else {
                    self.last_revisions[idx] = rev;
                }
                continue;
            }
            pending_topics.push((idx, topic, rev, payload.to_string()));
        }

        if frame_key.is_none() && pending_topics.is_empty() {
            return Ok(());
        }

        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        if let Some((scope_str, oid)) = frame_key {
            let inserted = tx
                .execute(
                    "INSERT OR IGNORE INTO frames(epoch,scope,oid,body) VALUES(?1,?2,?3,?4)",
                    params![self.epoch, scope_str, oid, body.to_string()],
                )
                .map_err(|e| e.to_string())?;
            if inserted == 1 && i["provider_present"] == true {
                if let Some(label) = c["active_ui_prompt"].as_str() {
                    tx.execute(
                        "UPDATE waits SET done_seq=?1 WHERE done_seq IS NULL AND scope=?2 AND label=?3",
                        params![tx.last_insert_rowid(), scope_str, label],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            save_mark(&tx, i)?;
        }
        for &(_, topic, rev, ref payload_json) in &pending_topics {
            tx.execute(
                "INSERT OR IGNORE INTO topic_events(epoch,store_seq,topic,revision,body) VALUES(?1,?2,?3,?4,?5)",
                params![self.epoch, store_seq, topic, rev as i64, payload_json],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        for (idx, _, rev, _) in pending_topics {
            self.last_revisions[idx] = rev;
        }
        self.context_live_in_epoch = next_context_live;
        Ok(())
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
fn validate_topic(raw: &str) -> Result<&'static str, String> {
    OBSERVED_TOPICS
        .iter()
        .copied()
        .find(|&t| t == raw)
        .ok_or_else(|| {
            format!("unknown topic '{raw}'; expected context, resources, actions, or governance")
        })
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
        Some("topics-latest") => {
            if let Some(raw_topic) = req.get("topic").and_then(Value::as_str) {
                let topic = validate_topic(raw_topic)?;
                let row = db
                    .query_row(
                        "SELECT seq,epoch,store_seq,topic,revision,body FROM topic_events WHERE epoch=(SELECT MAX(id) FROM epochs) AND topic=?1 ORDER BY seq DESC LIMIT 1",
                        [topic],
                        decode_topic_event,
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .filter(|ev| !ev["payload"].is_null());
                return Ok(json!({"ok":true,"topic":topic,"latest":row}));
            }
            if req.get("topic").is_some_and(|v| !v.is_null()) {
                return Err("invalid topic; expected string".into());
            }
            let mut map = serde_json::Map::new();
            for &topic in &OBSERVED_TOPICS {
                let row = db
                    .query_row(
                        "SELECT seq,epoch,store_seq,topic,revision,body FROM topic_events WHERE epoch=(SELECT MAX(id) FROM epochs) AND topic=?1 ORDER BY seq DESC LIMIT 1",
                        [topic],
                        decode_topic_event,
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .filter(|ev| !ev["payload"].is_null());
                map.insert(topic.to_string(), row.unwrap_or(Value::Null));
            }
            Ok(json!({"ok":true,"topics":map}))
        }
        Some("topics-since") => {
            let after = req["after"]
                .as_i64()
                .filter(|v| *v >= 0)
                .ok_or("missing or invalid cursor")?;
            let rows = if let Some(raw_topic) = req.get("topic").and_then(Value::as_str) {
                let topic = validate_topic(raw_topic)?;
                let mut q = db
                    .prepare("SELECT seq,epoch,store_seq,topic,revision,body FROM topic_events WHERE seq>?1 AND topic=?2 ORDER BY seq LIMIT 8")
                    .map_err(|e| e.to_string())?;
                let collected = q
                    .query_map(params![after, topic], decode_topic_event)
                    .map_err(|e| e.to_string())?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                collected
            } else if req.get("topic").is_some_and(|v| !v.is_null()) {
                return Err("invalid topic; expected string".into());
            } else {
                let mut q = db
                    .prepare("SELECT seq,epoch,store_seq,topic,revision,body FROM topic_events WHERE seq>?1 ORDER BY seq LIMIT 8")
                    .map_err(|e| e.to_string())?;
                let collected = q
                    .query_map([after], decode_topic_event)
                    .map_err(|e| e.to_string())?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                collected
            };
            Ok(json!({"ok":true,"records":rows}))
        }
        _ => Err("expected latest, since, topics-latest, or topics-since".into()),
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
fn decode_topic_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let seq: i64 = row.get(0)?;
    let epoch: i64 = row.get(1)?;
    let store_seq: i64 = row.get(2)?;
    let topic: String = row.get(3)?;
    let revision: i64 = row.get(4)?;
    let raw: String = row.get(5)?;
    let payload: Value = serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(json!({
        "seq": seq,
        "epoch": epoch,
        "store_seq": store_seq,
        "topic": topic,
        "revision": revision,
        "payload": payload,
    }))
}
