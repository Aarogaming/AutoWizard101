//! `replay_index`: Embedded SQLite WAL replay metadata index (`PROP-REPLAY-IDX-01`)
//! storing `EpisodeProvenanceHeader` + `ach_hypothesis` for instant Studio queries.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.replay.index",
        inputs: &["episode-headers", "evidence"],
        outputs: &["query-results"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::path::Path;

use maelstrom_core::decision_record::EvidenceChain;
use maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark;
use maelstrom_core::recording_env::RecordedEncounterProvider;
use maelstrom_core::repro_bundle::{EpisodeOutcome, EpisodeProvenanceHeader, ReproBundle};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

pub struct ReplayIndexStore {
    conn: Connection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayIndexRow {
    pub episode_id: String,
    pub workspace_slug: String,
    pub outcome: String,
    pub ach_hypothesis: Option<String>,
    pub pinned_golden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceLinkRow {
    pub decision_id: String,
    pub workspace_slug: String,
    pub chain: EvidenceChain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowBookmarkRow {
    pub bookmark_id: String,
    pub workspace_slug: String,
    pub episode_id: String,
    pub bookmark: ShadowDisagreementBookmark,
}

/// Indexed hash-pinned recorded encounter entry (`PROP-RECORDING-ENV-01` + `PROP-REPLAY-IDX-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedEncounterIndexRow {
    pub session_id: String,
    pub replay_namespace: String,
    pub game_id: String,
    pub target_window_id: String,
    pub build_id: String,
    pub manifest_path: String,
    pub manifest_sha256: String,
    pub frame_count: usize,
    pub asset_count: usize,
    pub start_time_ms: u64,
    pub end_time_ms: u64,
    pub pinned_golden: bool,
}

impl ReplayIndexStore {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        let conn = Connection::open(db_path).map_err(|e| format!("sqlite open: {e}"))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("sqlite WAL: {e}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS episodes (
                episode_id TEXT PRIMARY KEY,
                workspace_slug TEXT NOT NULL,
                pack_version TEXT NOT NULL,
                game_build TEXT NOT NULL,
                lighting_regime TEXT NOT NULL,
                p99_latency_ms REAL NOT NULL,
                outcome TEXT NOT NULL,
                ach_hypothesis TEXT,
                bytes INTEGER NOT NULL,
                last_accessed_ms INTEGER NOT NULL,
                pinned_golden INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_episodes_ws_hyp
                ON episodes(workspace_slug, ach_hypothesis);
            CREATE TABLE IF NOT EXISTS evidence_links (
                decision_id TEXT PRIMARY KEY,
                workspace_slug TEXT NOT NULL,
                observation_id TEXT NOT NULL,
                fact_revision INTEGER NOT NULL,
                proposal_id TEXT NOT NULL,
                receipt_id TEXT NOT NULL,
                outcome_id TEXT,
                trace_id TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_evidence_ws_obs
                ON evidence_links(workspace_slug, observation_id);
            CREATE TABLE IF NOT EXISTS shadow_bookmarks (
                bookmark_id TEXT PRIMARY KEY,
                workspace_slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                timestamp_ms REAL NOT NULL,
                predicted_heading_rad REAL NOT NULL,
                human_heading_rad REAL NOT NULL,
                angular_error_deg REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_shadow_ws_ep
                ON shadow_bookmarks(workspace_slug, episode_id);
            CREATE TABLE IF NOT EXISTS recorded_encounters (
                session_id TEXT PRIMARY KEY,
                replay_namespace TEXT NOT NULL,
                game_id TEXT NOT NULL,
                target_window_id TEXT NOT NULL,
                build_id TEXT NOT NULL,
                manifest_path TEXT NOT NULL,
                manifest_sha256 TEXT NOT NULL,
                frame_count INTEGER NOT NULL,
                asset_count INTEGER NOT NULL,
                start_time_ms INTEGER NOT NULL,
                end_time_ms INTEGER NOT NULL,
                pinned_golden INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_rec_enc_game_build
                ON recorded_encounters(game_id, build_id);",
        )
        .map_err(|e| format!("sqlite schema: {e}"))?;
        Ok(Self { conn })
    }

    pub fn upsert_episode(
        &self,
        workspace_slug: &str,
        header: &EpisodeProvenanceHeader,
        ach_hypothesis: Option<&str>,
    ) -> Result<(), String> {
        let outcome_str = match header.outcome {
            EpisodeOutcome::Success => "Success",
            EpisodeOutcome::Snag => "Snag",
            EpisodeOutcome::UiMiss => "UiMiss",
            EpisodeOutcome::HumanOverride => "HumanOverride",
        };
        self.conn
            .execute(
                "INSERT INTO episodes (
                    episode_id, workspace_slug, pack_version, game_build, lighting_regime,
                    p99_latency_ms, outcome, ach_hypothesis, bytes, last_accessed_ms, pinned_golden
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(episode_id) DO UPDATE SET
                    last_accessed_ms = excluded.last_accessed_ms,
                    pinned_golden = excluded.pinned_golden,
                    ach_hypothesis = excluded.ach_hypothesis",
                params![
                    header.episode_id,
                    workspace_slug,
                    header.pack_version,
                    header.game_build,
                    header.lighting_regime,
                    header.p99_latency_ms,
                    outcome_str,
                    ach_hypothesis,
                    header.bytes as i64,
                    header.last_accessed_ms as i64,
                    if header.pinned_golden { 1i64 } else { 0i64 },
                ],
            )
            .map_err(|e| format!("sqlite upsert: {e}"))?;
        Ok(())
    }

    pub fn query_by_workspace_and_hypothesis(
        &self,
        workspace_slug: &str,
        ach_hypothesis: Option<&str>,
    ) -> Result<Vec<ReplayIndexRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT episode_id, workspace_slug, outcome, ach_hypothesis, pinned_golden
                 FROM episodes
                 WHERE workspace_slug = ?1
                   AND (?2 IS NULL OR ach_hypothesis = ?2)
                 ORDER BY last_accessed_ms DESC",
            )
            .map_err(|e| format!("sqlite prepare: {e}"))?;
        let rows = stmt
            .query_map(params![workspace_slug, ach_hypothesis], |row| {
                Ok(ReplayIndexRow {
                    episode_id: row.get(0)?,
                    workspace_slug: row.get(1)?,
                    outcome: row.get(2)?,
                    ach_hypothesis: row.get(3)?,
                    pinned_golden: row.get::<_, i64>(4)? != 0,
                })
            })
            .map_err(|e| format!("sqlite query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("sqlite row: {e}"))?);
        }
        Ok(out)
    }

    pub fn upsert_evidence_chain(
        &self,
        workspace_slug: &str,
        decision_id: &str,
        chain: &EvidenceChain,
    ) -> Result<(), String> {
        if !chain.is_complete() || decision_id.trim().is_empty() {
            return Err("incomplete EvidenceChain cannot be persisted".to_string());
        }
        self.conn
            .execute(
                "INSERT INTO evidence_links (
                    decision_id, workspace_slug, observation_id, fact_revision,
                    proposal_id, receipt_id, outcome_id, trace_id
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(decision_id) DO UPDATE SET
                    observation_id = excluded.observation_id,
                    fact_revision = excluded.fact_revision,
                    proposal_id = excluded.proposal_id,
                    receipt_id = excluded.receipt_id,
                    outcome_id = excluded.outcome_id,
                    trace_id = excluded.trace_id",
                params![
                    decision_id,
                    workspace_slug,
                    chain.observation_id,
                    chain.fact_revision as i64,
                    chain.proposal_id,
                    chain.receipt_id,
                    chain.outcome_id,
                    chain.trace_id,
                ],
            )
            .map_err(|e| format!("sqlite evidence upsert: {e}"))?;
        Ok(())
    }

    pub fn query_evidence_chain(
        &self,
        workspace_slug: &str,
        decision_id: Option<&str>,
    ) -> Result<Vec<EvidenceLinkRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT decision_id, workspace_slug, observation_id, fact_revision,
                        proposal_id, receipt_id, outcome_id, trace_id
                 FROM evidence_links
                 WHERE workspace_slug = ?1
                   AND (?2 IS NULL OR decision_id = ?2)
                 ORDER BY fact_revision DESC, decision_id ASC",
            )
            .map_err(|e| format!("sqlite evidence prepare: {e}"))?;
        let rows = stmt
            .query_map(params![workspace_slug, decision_id], |row| {
                Ok(EvidenceLinkRow {
                    decision_id: row.get(0)?,
                    workspace_slug: row.get(1)?,
                    chain: EvidenceChain {
                        observation_id: row.get(2)?,
                        fact_revision: row.get::<_, i64>(3)?.max(0) as u64,
                        proposal_id: row.get(4)?,
                        receipt_id: row.get(5)?,
                        outcome_id: row.get(6)?,
                        trace_id: row.get(7)?,
                    },
                })
            })
            .map_err(|e| format!("sqlite evidence query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("sqlite evidence row: {e}"))?);
        }
        Ok(out)
    }

    pub fn upsert_shadow_bookmarks(
        &self,
        workspace_slug: &str,
        episode_id: &str,
        bookmarks: &[ShadowDisagreementBookmark],
    ) -> Result<usize, String> {
        if workspace_slug.trim().is_empty() || episode_id.trim().is_empty() {
            return Err("workspace_slug and episode_id must be non-empty".to_string());
        }
        let mut count = 0usize;
        for (idx, bm) in bookmarks.iter().enumerate() {
            let bookmark_id = format!("{episode_id}:shadow:{idx}:{:.0}", bm.timestamp_ms);
            self.conn
                .execute(
                    "INSERT INTO shadow_bookmarks (
                        bookmark_id, workspace_slug, episode_id, timestamp_ms,
                        predicted_heading_rad, human_heading_rad, angular_error_deg
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    ON CONFLICT(bookmark_id) DO UPDATE SET
                        predicted_heading_rad = excluded.predicted_heading_rad,
                        human_heading_rad = excluded.human_heading_rad,
                        angular_error_deg = excluded.angular_error_deg",
                    params![
                        bookmark_id,
                        workspace_slug,
                        episode_id,
                        bm.timestamp_ms,
                        bm.predicted_heading_rad,
                        bm.human_heading_rad,
                        bm.angular_error_deg,
                    ],
                )
                .map_err(|e| format!("sqlite shadow bookmark upsert: {e}"))?;
            count += 1;
        }
        Ok(count)
    }

    pub fn query_shadow_bookmarks(
        &self,
        workspace_slug: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ShadowBookmarkRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT bookmark_id, workspace_slug, episode_id, timestamp_ms,
                        predicted_heading_rad, human_heading_rad, angular_error_deg
                 FROM shadow_bookmarks
                 WHERE workspace_slug = ?1
                   AND (?2 IS NULL OR episode_id = ?2)
                 ORDER BY timestamp_ms ASC, bookmark_id ASC",
            )
            .map_err(|e| format!("sqlite shadow bookmark prepare: {e}"))?;
        let rows = stmt
            .query_map(params![workspace_slug, episode_id], |row| {
                Ok(ShadowBookmarkRow {
                    bookmark_id: row.get(0)?,
                    workspace_slug: row.get(1)?,
                    episode_id: row.get(2)?,
                    bookmark: ShadowDisagreementBookmark {
                        timestamp_ms: row.get(3)?,
                        predicted_heading_rad: row.get(4)?,
                        human_heading_rad: row.get(5)?,
                        angular_error_deg: row.get(6)?,
                    },
                })
            })
            .map_err(|e| format!("sqlite shadow bookmark query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("sqlite shadow bookmark row: {e}"))?);
        }
        Ok(out)
    }

    /// Persists a `ReproBundle` only after scrubbing PII, secrets, and user profile paths
    /// (`PROP-SEC-01`). Returns the number of redactions applied.
    pub fn upsert_redacted_repro_bundle(&self, bundle: &ReproBundle) -> Result<usize, String> {
        let (safe, redactions) = bundle.redacted_for_export();
        self.upsert_episode(
            &safe.workspace_slug,
            &safe.provenance,
            safe.ach_hypothesis.as_deref(),
        )?;
        Ok(redactions)
    }

    /// Auto-purges unpinned (`pinned_golden = 0`) episodes older than `ttl_ms` relative to
    /// `now_ms`, cascading to their `shadow_bookmarks` (`PROP-SEC-01`). Pinned golden fixtures
    /// are never deleted.
    pub fn purge_expired_episodes(&self, now_ms: u64, ttl_ms: u64) -> Result<usize, String> {
        let cutoff = now_ms.saturating_sub(ttl_ms) as i64;
        self.conn
            .execute(
                "DELETE FROM shadow_bookmarks
                 WHERE episode_id IN (
                     SELECT episode_id FROM episodes
                     WHERE pinned_golden = 0 AND last_accessed_ms < ?1
                 )",
                params![cutoff],
            )
            .map_err(|e| format!("sqlite ttl cascade shadow_bookmarks: {e}"))?;
        let deleted = self
            .conn
            .execute(
                "DELETE FROM episodes
                 WHERE pinned_golden = 0 AND last_accessed_ms < ?1",
                params![cutoff],
            )
            .map_err(|e| format!("sqlite ttl purge episodes: {e}"))?;
        Ok(deleted)
    }

    /// Indexes a verified [`RecordedEncounterProvider`] manifest in SQLite (`PROP-RECORDING-ENV-01`).
    /// Fails closed if `manifest_sha256` is not 64 hex chars, `manifest_path` is empty, or the
    /// manifest has zero frames. Re-indexing never clears `pinned_golden`: an unpinned re-index of
    /// a golden fixture keeps the pin, so the purge cannot delete it. Different content
    /// (`manifest_sha256`) under a pinned session is refused unless `pinned_golden` is true.
    pub fn upsert_recorded_encounter(
        &self,
        provider: &RecordedEncounterProvider,
        manifest_path: &str,
        manifest_sha256: &str,
        pinned_golden: bool,
    ) -> Result<(), String> {
        let m = provider.manifest();
        if m.frames.is_empty() {
            return Err("cannot index empty recorded encounter timeline".to_string());
        }
        if manifest_path.trim().is_empty() {
            return Err("manifest_path must be non-empty".to_string());
        }
        if manifest_sha256.len() != 64 || !manifest_sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("manifest_sha256 must be a 64-character hex SHA-256 digest".to_string());
        }
        // A golden pin is bound to the content it was pinned with. Different content under a
        // pinned session_id would silently change the benchmark, so it needs an explicit re-pin.
        let existing: Option<(String, i32)> = self
            .conn
            .query_row(
                "SELECT manifest_sha256, pinned_golden FROM recorded_encounters
                 WHERE session_id = ?1",
                params![m.session_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|e| format!("sqlite read recorded_encounters: {e}"))?;
        if let Some((old_sha, pinned)) = existing {
            if pinned != 0 && !old_sha.eq_ignore_ascii_case(manifest_sha256) && !pinned_golden {
                return Err(format!(
                    "session '{}' is a pinned golden fixture with different content; \
                     re-index with pinned_golden=true to replace it",
                    m.session_id
                ));
            }
        }
        let start_ms = m.frames[0].clock.virtual_time_ms;
        let end_ms = m
            .frames
            .last()
            .map(|f| f.clock.virtual_time_ms)
            .unwrap_or(start_ms);
        self.conn
            .execute(
                "INSERT INTO recorded_encounters (
                    session_id, replay_namespace, game_id, target_window_id, build_id,
                    manifest_path, manifest_sha256, frame_count, asset_count,
                    start_time_ms, end_time_ms, pinned_golden
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(session_id) DO UPDATE SET
                    replay_namespace = excluded.replay_namespace,
                    game_id = excluded.game_id,
                    target_window_id = excluded.target_window_id,
                    build_id = excluded.build_id,
                    manifest_path = excluded.manifest_path,
                    manifest_sha256 = excluded.manifest_sha256,
                    frame_count = excluded.frame_count,
                    asset_count = excluded.asset_count,
                    start_time_ms = excluded.start_time_ms,
                    end_time_ms = excluded.end_time_ms,
                    pinned_golden = MAX(recorded_encounters.pinned_golden, excluded.pinned_golden)",
                params![
                    m.session_id,
                    provider.namespace().as_str(),
                    m.game_id,
                    m.target_window_id,
                    m.viewport.build_id,
                    manifest_path,
                    manifest_sha256,
                    m.frames.len() as i64,
                    m.assets.len() as i64,
                    start_ms as i64,
                    end_ms as i64,
                    i32::from(pinned_golden),
                ],
            )
            .map_err(|e| format!("sqlite upsert recorded_encounters: {e}"))?;
        Ok(())
    }

    /// Queries indexed recorded encounters filtered by optional `game_id` and `build_id`.
    pub fn query_recorded_encounters(
        &self,
        game_id: Option<&str>,
        build_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RecordedEncounterIndexRow>, String> {
        let bounded = limit.clamp(1, 500) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT session_id, replay_namespace, game_id, target_window_id, build_id,
                        manifest_path, manifest_sha256, frame_count, asset_count,
                        start_time_ms, end_time_ms, pinned_golden
                 FROM recorded_encounters
                 WHERE (?1 IS NULL OR game_id = ?1)
                   AND (?2 IS NULL OR build_id = ?2)
                 ORDER BY pinned_golden DESC, start_time_ms DESC, session_id ASC
                 LIMIT ?3",
            )
            .map_err(|e| format!("sqlite prepare recorded_encounters: {e}"))?;
        let rows = stmt
            .query_map(params![game_id, build_id, bounded], |r| {
                Ok(RecordedEncounterIndexRow {
                    session_id: r.get(0)?,
                    replay_namespace: r.get(1)?,
                    game_id: r.get(2)?,
                    target_window_id: r.get(3)?,
                    build_id: r.get(4)?,
                    manifest_path: r.get(5)?,
                    manifest_sha256: r.get(6)?,
                    frame_count: r.get::<_, i64>(7)?.max(0) as usize,
                    asset_count: r.get::<_, i64>(8)?.max(0) as usize,
                    start_time_ms: r.get::<_, i64>(9)?.max(0) as u64,
                    end_time_ms: r.get::<_, i64>(10)?.max(0) as u64,
                    pinned_golden: r.get::<_, i32>(11)? != 0,
                })
            })
            .map_err(|e| format!("sqlite query recorded_encounters: {e}"))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| format!("sqlite row recorded_encounters: {e}"))?);
        }
        Ok(out)
    }

    /// Purges unpinned (`pinned_golden = 0`) recorded encounters older than `cutoff_start_ms`,
    /// preserving pinned golden fixtures (`PROP-PROTECTED-REPLAY-01`).
    pub fn purge_unpinned_recorded_encounters(
        &self,
        cutoff_start_ms: u64,
    ) -> Result<usize, String> {
        self.conn
            .execute(
                "DELETE FROM recorded_encounters
                 WHERE pinned_golden = 0 AND start_time_ms < ?1",
                params![cutoff_start_ms as i64],
            )
            .map_err(|e| format!("sqlite purge recorded_encounters: {e}"))
    }

    /// Exports a deterministic JSONL timeline for one stored episode: its provenance header
    /// (`/episode/provenance`, stamped with the row's last access time) and its shadow bookmarks
    /// (`/shadow/disagreement`) in timestamp order, then the workspace's evidence chains
    /// (`/evidence/chain`). Evidence rows record neither an episode nor a time, so they are marked
    /// workspace-scoped, ordered by fact revision, and carry neither (`PROP-REPLAY-IDX-01`).
    /// An episode that is not stored is an error.
    pub fn export_episode_timeline_jsonl(
        &self,
        workspace_slug: &str,
        episode_id: &str,
    ) -> Result<String, String> {
        let mut records: Vec<(u64, &'static str, serde_json::Value)> = Vec::new();

        // 1. Episode provenance header
        let mut ep_stmt = self
            .conn
            .prepare(
                "SELECT pack_version, game_build, lighting_regime, p99_latency_ms,
                        outcome, ach_hypothesis, bytes, last_accessed_ms, pinned_golden
                 FROM episodes
                 WHERE workspace_slug = ?1 AND episode_id = ?2",
            )
            .map_err(|e| format!("sqlite timeline ep prepare: {e}"))?;
        let ep_rows = ep_stmt
            .query_map(params![workspace_slug, episode_id], |row| {
                let ts = row.get::<_, i64>(7)?.max(0) as u64;
                Ok((
                    ts,
                    serde_json::json!({
                        "channel": "/episode/provenance",
                        "timestamp_ms": ts,
                        "workspace_slug": workspace_slug,
                        "episode_id": episode_id,
                        "pack_version": row.get::<_, String>(0)?,
                        "game_build": row.get::<_, String>(1)?,
                        "lighting_regime": row.get::<_, String>(2)?,
                        "p99_latency_ms": row.get::<_, f64>(3)?,
                        "outcome": row.get::<_, String>(4)?,
                        "ach_hypothesis": row.get::<_, Option<String>>(5)?,
                        "bytes": row.get::<_, i64>(6)?,
                        "pinned_golden": row.get::<_, i64>(8)? != 0,
                    }),
                ))
            })
            .map_err(|e| format!("sqlite timeline ep query: {e}"))?;
        for r in ep_rows {
            let (ts, val) = r.map_err(|e| format!("sqlite timeline ep row: {e}"))?;
            records.push((ts, "/episode/provenance", val));
        }

        if records.is_empty() {
            return Err(format!(
                "episode '{episode_id}' is not stored in workspace '{workspace_slug}'"
            ));
        }

        // 2. Shadow disagreement bookmarks for this episode
        for bm in self.query_shadow_bookmarks(workspace_slug, Some(episode_id))? {
            let ts = bm.bookmark.timestamp_ms.max(0.0) as u64;
            records.push((
                ts,
                "/shadow/disagreement",
                serde_json::json!({
                    "channel": "/shadow/disagreement",
                    "timestamp_ms": ts,
                    "workspace_slug": workspace_slug,
                    "episode_id": episode_id,
                    "bookmark_id": bm.bookmark_id,
                    "bookmark": bm.bookmark,
                }),
            ));
        }

        records.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        let mut lines: Vec<String> = records.into_iter().map(|(_, _, v)| v.to_string()).collect();

        // 3. Evidence chains: workspace-wide, after the timed records (the query is newest first).
        for ev in self
            .query_evidence_chain(workspace_slug, None)?
            .into_iter()
            .rev()
        {
            lines.push(
                serde_json::json!({
                    "channel": "/evidence/chain",
                    "scope": "workspace",
                    "workspace_slug": workspace_slug,
                    "decision_id": ev.decision_id,
                    "chain": ev.chain,
                })
                .to_string(),
            );
        }
        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_wal_replay_index_upserts_and_queries_by_hypothesis() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = ReplayIndexStore::open(&dir.path().join("index.sqlite")).expect("open");
        store
            .upsert_episode(
                "minecraft",
                &EpisodeProvenanceHeader {
                    episode_id: "ep_1".into(),
                    pack_version: "0.1.0".into(),
                    game_build: "1.21".into(),
                    lighting_regime: "night_fog".into(),
                    p99_latency_ms: 24.0,
                    outcome: EpisodeOutcome::Snag,
                    bytes: 4096,
                    last_accessed_ms: 1000,
                    pinned_golden: true,
                },
                Some("H1_snag"),
            )
            .expect("upsert");

        let hits = store
            .query_by_workspace_and_hypothesis("minecraft", Some("H1_snag"))
            .expect("query");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].episode_id, "ep_1");
        assert!(hits[0].pinned_golden);

        let chain = EvidenceChain {
            observation_id: "obs-1".into(),
            fact_revision: 7,
            proposal_id: "prop-1".into(),
            receipt_id: "rcpt-1".into(),
            outcome_id: Some("out-1".into()),
            trace_id: Some("trace-abc".into()),
        };
        store
            .upsert_evidence_chain("minecraft", "dec-1", &chain)
            .expect("upsert evidence");
        let links = store
            .query_evidence_chain("minecraft", Some("dec-1"))
            .expect("query evidence");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].chain, chain);

        let bm = ShadowDisagreementBookmark {
            timestamp_ms: 420.0,
            predicted_heading_rad: 0.1,
            human_heading_rad: 1.2,
            angular_error_deg: 63.0,
        };
        assert_eq!(
            store
                .upsert_shadow_bookmarks("minecraft", "ep_1", &[bm.clone()])
                .expect("upsert shadow"),
            1
        );
        let bms = store
            .query_shadow_bookmarks("minecraft", Some("ep_1"))
            .expect("query shadow");
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].bookmark, bm);

        let timeline = store
            .export_episode_timeline_jsonl("minecraft", "ep_1")
            .expect("export");
        let records: Vec<serde_json::Value> = timeline
            .lines()
            .map(|line| serde_json::from_str(line).expect("json line"))
            .collect();
        assert_eq!(records.len(), 3);
        let evidence = &records[2];
        assert_eq!(evidence["channel"], "/evidence/chain");
        assert_eq!(evidence["scope"], "workspace");
        assert!(evidence.get("episode_id").is_none());
        assert!(evidence.get("timestamp_ms").is_none());
        assert!(store
            .export_episode_timeline_jsonl("minecraft", "ep_missing")
            .is_err());
    }

    #[test]
    fn replay_index_redacts_repro_bundle_and_purges_expired_unpinned_episodes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = ReplayIndexStore::open(&dir.path().join("sec_ttl.sqlite")).expect("open");

        let bundle = ReproBundle {
            bundle_id: "b-sec".into(),
            workspace_slug: "minecraft".into(),
            provenance: EpisodeProvenanceHeader {
                episode_id: "ep_expired".into(),
                pack_version: "0.1.0".into(),
                game_build: "1.21".into(),
                lighting_regime: "day".into(),
                p99_latency_ms: 12.0,
                outcome: EpisodeOutcome::Snag,
                bytes: 2048,
                last_accessed_ms: 1_000,
                pinned_golden: false,
            },
            ach_hypothesis: Some("api_key=supersecret for alice@example.com".into()),
            audit_notes: vec!["C:\\Users\\aarog\\Desktop\\dump.txt".into()],
        };
        let redactions = store
            .upsert_redacted_repro_bundle(&bundle)
            .expect("upsert redacted");
        assert!(redactions >= 3);

        let rows = store
            .query_by_workspace_and_hypothesis("minecraft", None)
            .expect("query");
        assert_eq!(rows.len(), 1);
        let hyp = rows[0].ach_hypothesis.as_deref().unwrap_or_default();
        assert!(!hyp.contains("supersecret"));
        assert!(!hyp.contains("alice@example.com"));
        assert!(hyp.contains("[REDACTED_SECRET]"));
        assert!(hyp.contains("[REDACTED_EMAIL]"));

        // Add a shadow bookmark on ep_expired and a pinned golden episode at the same old timestamp.
        store
            .upsert_shadow_bookmarks(
                "minecraft",
                "ep_expired",
                &[ShadowDisagreementBookmark {
                    timestamp_ms: 50.0,
                    predicted_heading_rad: 0.0,
                    human_heading_rad: 0.5,
                    angular_error_deg: 28.6,
                }],
            )
            .expect("upsert shadow");
        store
            .upsert_episode(
                "minecraft",
                &EpisodeProvenanceHeader {
                    episode_id: "ep_golden".into(),
                    pack_version: "0.1.0".into(),
                    game_build: "1.21".into(),
                    lighting_regime: "day".into(),
                    p99_latency_ms: 10.0,
                    outcome: EpisodeOutcome::Success,
                    bytes: 1024,
                    last_accessed_ms: 1_000,
                    pinned_golden: true,
                },
                None,
            )
            .expect("upsert golden");

        // Purge with now_ms=10_000, ttl_ms=5_000 (cutoff=5_000): deletes ep_expired + its bookmarks, keeps ep_golden.
        let purged = store
            .purge_expired_episodes(10_000, 5_000)
            .expect("ttl purge");
        assert_eq!(purged, 1);
        let remaining = store
            .query_by_workspace_and_hypothesis("minecraft", None)
            .expect("query after purge");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].episode_id, "ep_golden");
        let bms = store
            .query_shadow_bookmarks("minecraft", Some("ep_expired"))
            .expect("query cascaded bookmarks");
        assert!(bms.is_empty());
    }

    #[test]
    fn recorded_encounters_index_upserts_queries_fails_closed_and_preserves_pinned_golden() {
        use maelstrom_core::recording_env::{
            ClockAlignment, NeutralRecordedObservation, ObservationBinding, RecordedAssetKind,
            RecordedAssetRef, RecordedFrameRecord, RecordingManifest, ReplayModalityMask,
            ReplayNamespace, ViewportMetadata,
        };
        use std::collections::BTreeMap;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = ReplayIndexStore::open(&dir.path().join("idx.sqlite")).expect("open");

        let make_provider = |session: &str, start_ms: u64| {
            let ns = ReplayNamespace::new(session).expect("ns");
            let binding = ObservationBinding {
                target_session_id: session.to_string(),
                target_window_id: "hwnd-1".to_string(),
                encounter_id: "enc-1".to_string(),
                actor_id: "wiz-1".to_string(),
                round: Some(1),
                revision: 1,
                card_instance_id: None,
            };
            let clock = ClockAlignment {
                source_clock_ms: start_ms,
                virtual_time_ms: start_ms,
                uncertainty_ms: 2,
                gap_ms: 0,
            };
            let obs = NeutralRecordedObservation {
                replay_namespace: ns,
                binding: binding.clone(),
                clock,
                modalities: ReplayModalityMask {
                    pixels: false,
                    ui_tree: false,
                    telemetry: true,
                },
                in_combat: Some(true),
                entities: Vec::new(),
                party_vitals: Vec::new(),
                ordered_interrupts: Vec::new(),
                mitigation_expiries: Vec::new(),
                legal_action_candidates: Vec::new(),
                ui_tree_nodes: Vec::new(),
                events: Vec::new(),
                field_provenance: BTreeMap::new(),
                raw_unknown_fields: BTreeMap::new(),
            };
            let d = "a".repeat(64);
            let mut hashes = BTreeMap::new();
            hashes.insert("a0".to_string(), d.clone());
            let manifest = RecordingManifest {
                schema_version: 1,
                session_id: session.to_string(),
                target_window_id: "hwnd-1".to_string(),
                game_id: "wizard101".to_string(),
                viewport: ViewportMetadata {
                    width: 1280,
                    height: 720,
                    dpi: 96,
                    build_id: "w101-r790258".to_string(),
                    schema_version: 1,
                },
                assets: vec![RecordedAssetRef {
                    asset_id: "a0".to_string(),
                    relative_path: "a0.json".to_string(),
                    sha256: d,
                    kind: RecordedAssetKind::TelemetrySnapshot,
                    byte_len: 10,
                }],
                frames: vec![RecordedFrameRecord {
                    frame_id: "f0".to_string(),
                    clock,
                    binding,
                    asset_ids: vec!["a0".to_string()],
                    pixel_observation: None,
                    ui_tree_observation: None,
                    telemetry_observation: Some(obs),
                    raw_unknown_fields: BTreeMap::new(),
                    scorer_truth: None,
                }],
            };
            RecordedEncounterProvider::import(manifest, &hashes).expect("import")
        };

        let p_old = make_provider("rec-old", 1_000);
        let p_golden = make_provider("rec-golden", 1_000);
        let sha = "b".repeat(64);

        // Fail closed on bad SHA-256.
        assert!(store
            .upsert_recorded_encounter(&p_old, "old.json", "not-a-sha", false)
            .is_err());

        store
            .upsert_recorded_encounter(&p_old, "old.json", &sha, false)
            .expect("upsert old");
        store
            .upsert_recorded_encounter(&p_golden, "golden.json", &sha, true)
            .expect("upsert golden");

        let all = store
            .query_recorded_encounters(Some("wizard101"), Some("w101-r790258"), 10)
            .expect("query");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].session_id, "rec-golden");

        // Re-indexing the golden fixture without the pin must not un-pin it.
        store
            .upsert_recorded_encounter(&p_golden, "golden.json", &sha, false)
            .expect("re-index golden unpinned");
        // Different content under the pinned session must not inherit the pin silently.
        let other_sha = "c".repeat(64);
        let err = store
            .upsert_recorded_encounter(&p_golden, "golden.json", &other_sha, false)
            .expect_err("changed golden content must be refused");
        assert!(err.contains("pinned golden fixture"), "{err}");
        store
            .upsert_recorded_encounter(&p_golden, "golden.json", &other_sha, true)
            .expect("explicit re-pin of new content");
        store
            .upsert_recorded_encounter(&p_golden, "golden.json", &sha, true)
            .expect("restore original golden content");
        let purged = store
            .purge_unpinned_recorded_encounters(5_000)
            .expect("purge");
        assert_eq!(purged, 1);
        let after = store
            .query_recorded_encounters(Some("wizard101"), None, 10)
            .expect("query after");
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].session_id, "rec-golden");
        assert!(after[0].pinned_golden);
    }
}
