//! `replay_index`: Embedded SQLite WAL replay metadata index (`PROP-REPLAY-IDX-01`)
//! storing `EpisodeProvenanceHeader` + `ach_hypothesis` for instant Studio queries.

use std::path::Path;

use maelstrom_core::decision_record::EvidenceChain;
use maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark;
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
                ON shadow_bookmarks(workspace_slug, episode_id);",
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

    /// Exports a unified, deterministic, timestamp-sorted JSONL episode timeline uniting
    /// `episodes` (`/episode/provenance`), `evidence_links` (`/evidence/chain`), and
    /// `shadow_bookmarks` (`/shadow/disagreement`) for MCAP/Rerun offline scrubbing
    /// (`PROP-REPLAY-IDX-01`, `AUDIT.md` Increment #4).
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

        // 2. Evidence chains for this workspace
        for ev in self.query_evidence_chain(workspace_slug, None)? {
            records.push((
                ev.chain.fact_revision,
                "/evidence/chain",
                serde_json::json!({
                    "channel": "/evidence/chain",
                    "timestamp_ms": ev.chain.fact_revision,
                    "workspace_slug": workspace_slug,
                    "episode_id": episode_id,
                    "decision_id": ev.decision_id,
                    "chain": ev.chain,
                }),
            ));
        }

        // 3. Shadow disagreement bookmarks for this episode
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
        let lines: Vec<String> = records.into_iter().map(|(_, _, v)| v.to_string()).collect();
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
}
