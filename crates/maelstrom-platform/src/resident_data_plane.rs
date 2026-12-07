#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `resident_data_plane`: Single-source-of-truth collector fact catalog, monotonic record store,
//! coalesced on-demand sampling, non-blocking bounded subscriber queues, and lock-free read-only
//! SQLite WAL inspection (`PROP-RESIDENT-RUNTIME-01`).
//!
//! # Invariants & Safety Boundaries
//! 1. **Facts != Authority != Actions:** Any number of consumers may call `catalog`, `get`,
//!    `sample`, `subscribe`, or `since` without acquiring `scheduler.lock` or `UserInputLease`.
//!    Consumers cannot write observations; only registered collectors publish.
//! 2. **Monotonic Ordering & Conflict Visibility:** Ordering is scoped to
//!    `(provider_id, target_session, session_epoch)`. Duplicate or older sequence arrivals change
//!    nothing and notify no subscriber. Disagreeing providers on the same `(target_session, key)`
//!    remain visible as distinct records plus an explicit `stated_conflict` note.
//! 3. **Absent != Zero / False:** Unobserved, missing, or expired (`age_ms > max_age_ms`) facts
//!    always return `FactPayload::Unknown { reason }`, never `false` or `0`.
//! 4. **Stalled-Consumer Isolation:** Each subscriber owns a bounded ring queue; a slow consumer
//!    drops only its own oldest updates and receives an exact `dropped_count`.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Arc;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::binary_bus::SidecarTelemetryPacket;
use maelstrom_core::data_service::{CallSpec, DataTopic, DataTopicMask, ModuleRegistry};
use maelstrom_reflex::kinetic_bus::{KineticStateSnapshot, SharedKineticSnapshot};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Module registry entry stacked into `module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.data.resident-plane",
        inputs: &[
            "collector-publications",
            "catalog-query",
            "get-max-age",
            "sample-request",
            "since-cursor",
        ],
        outputs: &[
            "fact-catalog",
            "data-record-envelope",
            "bounded-subscription-events",
        ],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Actions,
            DataTopic::Governance,
        ],
        publishes: &[DataTopic::Context, DataTopic::Resources],
    }],
    calls: &["platform.data.server"],
};

/// Refresh cadence declared by a registered collector (`PROP-RESIDENT-RUNTIME-01` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectorRefreshMode {
    /// Background collector publishes at its own frame/tick cadence while subscribed.
    Continuous,
    /// Collector produces a sample only when requested via `sample` or `get(max_age)`.
    OnDemand,
    /// Static pack/manifest metadata loaded at attach or workspace reload.
    Static,
}

/// Live vs. recorded replay namespace tag (`PROP-RESIDENT-RUNTIME-01` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordNamespace {
    /// Live target-session observation.
    Live,
    /// Recorded encounter / offline replay observation (cannot authorize live actuation).
    Replay,
}

/// Current availability of a cataloged fact, including *why* an unavailable fact is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FactAvailability {
    /// Collector is active and has published or can sample on demand.
    Available,
    /// Collector cannot currently supply this fact; `reason` states why.
    Unavailable {
        /// Human- and machine-readable unavailability reason (`"unpinned_build_fingerprint"`, `"no_active_window"`, etc.).
        reason: String,
    },
}

/// Discoverable catalog entry for one collector-provided fact (`PROP-RESIDENT-RUNTIME-01` §2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectorFactDescriptor {
    /// Canonical fact key (`"vital.health_ratio"`, `"hud.prompt_text"`).
    pub key: String,
    /// Logical value type (`"f64"`, `"string"`, `"bool"`, `"json"`).
    pub value_type: String,
    /// Measurement unit (`"ratio_0_1"`, `"utf8"`, `"radians"`, `"ms"`).
    pub unit: String,
    /// Data-service topic domain.
    pub domain: DataTopic,
    /// Target game-client session key (`"minecraft:pid4200:hwnd9001"` or `"workspace:minecraft"`).
    pub target_session: String,
    /// Provider identifier (`"wgc_roi_sensor"`, `"winrt_ocr"`, `"marionette_memory"`).
    pub provider_id: String,
    /// Relative collection cost (`1` = sub-ms ROI/memory, `10` = OCR, `100` = cold VLM).
    pub relative_cost: u32,
    /// Refresh cadence.
    pub refresh_mode: CollectorRefreshMode,
    /// Required permission floor (`"Observe"`).
    pub required_permission: String,
    /// Reviewed 64-hex build SHA-256 digests (`empty` = UI-only build-independent).
    pub reviewed_builds: Vec<String>,
    /// Current availability state.
    pub availability: FactAvailability,
}

/// Typed value or explicit `unknown(reason)` payload (`PROP-RESIDENT-RUNTIME-01` §3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FactPayload {
    /// Validated measured value.
    Present {
        /// JSON representation of the measured fact.
        value: Value,
    },
    /// Fact is absent, stale, or blocked; never coerced to `0` or `false`.
    Unknown {
        /// Exact missingness or staleness reason.
        reason: String,
    },
}

/// Canonical record shape returned identically across IPC, MCP, loopback, and in-process calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataRecordEnvelope {
    /// Fact key.
    pub key: String,
    /// Measured value or `unknown(reason)`.
    pub payload: FactPayload,
    /// Target client session identifier.
    pub target_session: String,
    /// Publishing collector / provider identifier.
    pub source: String,
    /// Global monotonic store sequence (`0` when synthesized for an unobserved `Unknown` lookup).
    pub sequence: u64,
    /// Provider-scoped monotonic sequence within `session_epoch`.
    pub provider_sequence: u64,
    /// Session epoch separating client restarts.
    pub session_epoch: u64,
    /// Capture timestamp in monotonic milliseconds.
    pub captured_at_ms: u64,
    /// Computed record age at query time (`now_ms.saturating_sub(captured_at_ms)`).
    pub age_ms: u64,
    /// Target executable SHA-256 build hash at capture time.
    pub build_hash: String,
    /// Collector confidence in `[0.0, 1.0]`.
    pub confidence: f64,
    /// `Live` vs. `Replay` namespace.
    pub namespace: RecordNamespace,
    /// Populated when multiple providers for `(target_session, key)` currently disagree.
    pub stated_conflict: Option<String>,
}

/// Bounded per-subscriber topic queue isolating slow or stalled consumers (`PROP-RESIDENT-RUNTIME-01` §4–5).
#[derive(Debug, Clone)]
pub struct BoundedDataSubscriber {
    /// Caller-assigned subscriber identifier.
    pub subscriber_id: String,
    /// Subscribed topic bitmask.
    pub topic_mask: DataTopicMask,
    /// Optional target-session filter (`None` = all observed game clients).
    pub target_filter: Option<String>,
    capacity: usize,
    queue: VecDeque<DataRecordEnvelope>,
    dropped_count: u64,
}

/// Drain receipt returned to a subscriber polling its bounded queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriberDrainBatch {
    /// Subscriber identifier.
    pub subscriber_id: String,
    /// Delivered envelopes in monotonic `sequence` order.
    pub records: Vec<DataRecordEnvelope>,
    /// Cumulative count of older records evicted because this subscriber fell behind `capacity`.
    pub dropped_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ProviderEpochKey {
    target_session: String,
    provider_id: String,
    session_epoch: u64,
    key: String,
}

/// Single-source-of-truth resident data plane coordinating catalog discovery, monotonic ingestion,
/// coalesced sampling, bounded `since` history, isolated per-client subscriptions, AND zero-SQLite
/// fast lanes (`PROP-M2M-BUS-01` Lane 1 wait-free `ArcSwap` + Lane 2 zero-copy `rkyv`).
pub struct ResidentDataPlane {
    catalog_entries: BTreeMap<(String, String, String), CollectorFactDescriptor>,
    /// Latest record per `(target_session, key, provider_id)` so multi-provider disagreements stay visible.
    latest_by_provider: BTreeMap<(String, String, String), DataRecordEnvelope>,
    /// High-water `provider_sequence` per `(target_session, provider_id, session_epoch, key)`.
    watermarks: BTreeMap<ProviderEpochKey, u64>,
    /// Last on-demand sample timestamp per `(target_session, key)` for burst coalescing.
    last_sampled_ms: BTreeMap<(String, String), (u64, DataRecordEnvelope)>,
    history: VecDeque<DataRecordEnvelope>,
    history_capacity: usize,
    subscribers: BTreeMap<String, BoundedDataSubscriber>,
    next_global_sequence: u64,
    /// Lane 1 (`PROP-M2M-BUS-01`): ~15ns wait-free atomic pointer snapshot for in-process Studio/reflex readers (zero Mutex, zero SQLite, zero pipe).
    kinetic_fast_lane: Arc<SharedKineticSnapshot>,
    /// Latest scalar primary meter cached for Lane 2 zero-copy `rkyv` export.
    last_primary_meter_f32: f32,
}

impl std::fmt::Debug for ResidentDataPlane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResidentDataPlane")
            .field("catalog_len", &self.catalog_entries.len())
            .field("next_global_sequence", &self.next_global_sequence)
            .finish()
    }
}

impl Default for ResidentDataPlane {
    fn default() -> Self {
        Self::new(512)
    }
}

impl ResidentDataPlane {
    /// Creates a resident data plane with bounded `history_capacity` (`min 16`).
    #[must_use]
    pub fn new(history_capacity: usize) -> Self {
        Self {
            catalog_entries: BTreeMap::new(),
            latest_by_provider: BTreeMap::new(),
            watermarks: BTreeMap::new(),
            last_sampled_ms: BTreeMap::new(),
            history: VecDeque::new(),
            history_capacity: history_capacity.max(16),
            subscribers: BTreeMap::new(),
            next_global_sequence: 1,
            kinetic_fast_lane: Arc::new(SharedKineticSnapshot::default()),
            last_primary_meter_f32: 0.0,
        }
    }

    /// Lane 1 (`~15 ns` wait-free `ArcSwap` handle): Clones the lock-free snapshot reader so
    /// in-process consumers (Studio UI, reflex loop, `EmulatorBrain`) read state with zero mutexes,
    /// zero JSON serialization, zero pipes, and zero SQLite I/O (`PROP-M2M-BUS-01`).
    #[must_use]
    pub fn kinetic_fast_lane_handle(&self) -> Arc<SharedKineticSnapshot> {
        Arc::clone(&self.kinetic_fast_lane)
    }

    /// Lane 2 (`< 1 µs` zero-copy `rkyv`): Serializes the latest summary into an aligned `rkyv`
    /// binary frame that cross-process or mmap sidecars validate & read in place via
    /// [`Self::read_rkyv_packet_zero_copy`] with zero JSON parsing or SQLite B-tree overhead.
    pub fn export_rkyv_telemetry_bytes(
        &self,
        workspace_slug: &str,
        drive_mode: &str,
        timestamp_ms: u64,
        state_hash: u64,
    ) -> Result<Vec<u8>, String> {
        let pkt = SidecarTelemetryPacket {
            schema_version: 1,
            timestamp_ms,
            workspace_slug: workspace_slug.to_string(),
            drive_mode: drive_mode.to_string(),
            primary_meter: self.last_primary_meter_f32,
            state_hash,
        };
        let aligned = pkt.to_rkyv_bytes()?;
        Ok(aligned.into_vec())
    }

    /// Lane 2 (`rkyv::access` zero-deserialization read): Validates and reads fields directly from
    /// raw `rkyv` bytes without heap-deserializing JSON or querying SQLite.
    pub fn read_rkyv_packet_zero_copy(bytes: &[u8]) -> Result<(String, u64, f32, u64), String> {
        let archived = SidecarTelemetryPacket::access_archived(bytes)?;
        Ok((
            archived.workspace_slug.as_str().to_string(),
            archived.timestamp_ms.to_native(),
            archived.primary_meter.to_native(),
            archived.state_hash.to_native(),
        ))
    }

    /// Registers or updates a collector's fact descriptor in the discoverable catalog.
    pub fn register_collector_fact(&mut self, descriptor: CollectorFactDescriptor) {
        let k = (
            descriptor.target_session.clone(),
            descriptor.key.clone(),
            descriptor.provider_id.clone(),
        );
        self.catalog_entries.insert(k, descriptor);
    }

    /// Populates catalog entries for every sensor declared in an [`AdapterManifest`], marking
    /// build-pinned sensors `Unavailable` if the manifest still uses `"auto"` build fingerprinting.
    pub fn seed_catalog_from_manifest(
        &mut self,
        manifest: &AdapterManifest,
        target_session: &str,
        window_attached: bool,
    ) {
        let fp_opt = manifest
            .game_build_fingerprint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto");
        for (fact_key, sensor) in &manifest.provides_data {
            let availability = if !window_attached {
                FactAvailability::Unavailable {
                    reason: "no_target_window_attached".to_string(),
                }
            } else if fp_opt.is_none() {
                FactAvailability::Unavailable {
                    reason: "unpinned_auto_build_fingerprint".to_string(),
                }
            } else {
                FactAvailability::Available
            };
            self.register_collector_fact(CollectorFactDescriptor {
                key: fact_key.clone(),
                value_type: format!("{sensor:?}"),
                unit: "normalized".to_string(),
                domain: DataTopic::Context,
                target_session: target_session.to_string(),
                provider_id: format!("manifest.sensor.{}", manifest.game_id),
                relative_cost: 5,
                refresh_mode: CollectorRefreshMode::OnDemand,
                required_permission: "Observe".to_string(),
                reviewed_builds: fp_opt.map(|s| vec![s.to_string()]).unwrap_or_default(),
                availability,
            });
        }
    }

    /// Verb 1 (`catalog`): Lists all registered facts, optionally filtered by `target_session`.
    #[must_use]
    pub fn catalog(&self, target_session_filter: Option<&str>) -> Vec<CollectorFactDescriptor> {
        self.catalog_entries
            .values()
            .filter(|d| {
                target_session_filter
                    .map(|f| d.target_session == f)
                    .unwrap_or(true)
            })
            .cloned()
            .collect()
    }

    /// Publishes one collector observation, rejecting unregistered collectors and duplicate or
    /// out-of-order `(target_session, provider_id, session_epoch, key)` sequences.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_collector_record(
        &mut self,
        target_session: &str,
        provider_id: &str,
        session_epoch: u64,
        provider_sequence: u64,
        key: &str,
        value: Value,
        captured_at_ms: u64,
        build_hash: &str,
        confidence: f64,
        namespace: RecordNamespace,
    ) -> Result<DataRecordEnvelope, String> {
        let cat_key = (
            target_session.to_string(),
            key.to_string(),
            provider_id.to_string(),
        );
        let Some(descriptor) = self.catalog_entries.get_mut(&cat_key) else {
            return Err(format!(
                "unregistered collector ({provider_id}) for ({target_session}, {key})"
            ));
        };
        if provider_sequence == 0 {
            return Err("provider_sequence must be >= 1".to_string());
        }
        let wm_key = ProviderEpochKey {
            target_session: target_session.to_string(),
            provider_id: provider_id.to_string(),
            session_epoch,
            key: key.to_string(),
        };
        if let Some(&highest) = self.watermarks.get(&wm_key) {
            if provider_sequence <= highest {
                return Err(format!(
                    "stale_or_duplicate_sequence: provider_sequence {provider_sequence} <= watermark {highest}"
                ));
            }
        }
        self.watermarks.insert(wm_key, provider_sequence);
        descriptor.availability = FactAvailability::Available;
        let domain = descriptor.domain;

        // Check whether any sibling provider for the same `(target_session, key)` disagrees.
        let mut disagreeing_providers = Vec::new();
        for ((ts, fk, prov), prev) in &self.latest_by_provider {
            if ts == target_session
                && fk == key
                && prov != provider_id
                && prev.namespace == namespace
            {
                if let FactPayload::Present { value: ref other_v } = prev.payload {
                    if *other_v != value {
                        disagreeing_providers.push(format!("{prov}={other_v}"));
                    }
                }
            }
        }
        let stated_conflict = (!disagreeing_providers.is_empty()).then(|| {
            format!(
                "provider disagreement on '{key}': {provider_id}={value} vs [{}]",
                disagreeing_providers.join(", ")
            )
        });

        let seq = self.next_global_sequence;
        self.next_global_sequence = self.next_global_sequence.saturating_add(1);

        let envelope = DataRecordEnvelope {
            key: key.to_string(),
            payload: FactPayload::Present { value },
            target_session: target_session.to_string(),
            source: provider_id.to_string(),
            sequence: seq,
            provider_sequence,
            session_epoch,
            captured_at_ms,
            age_ms: 0,
            build_hash: build_hash.to_string(),
            confidence: confidence.clamp(0.0, 1.0),
            namespace,
            stated_conflict,
        };

        if let FactPayload::Present { value: ref v } = envelope.payload {
            if let Some(f) = v.as_f64() {
                self.last_primary_meter_f32 = f as f32;
            }
        }
        // Push immediately to Lane 1 wait-free `ArcSwap` snapshot (~15 ns, zero locks, zero SQLite).
        self.kinetic_fast_lane.store(KineticStateSnapshot {
            lease_active: false,
            drive_mode: format!("Observe:{target_session}"),
            active_card_id: key.to_string(),
            last_frame_seq: seq,
        });

        self.latest_by_provider.insert(cat_key, envelope.clone());
        if self.history.len() >= self.history_capacity {
            let _ = self.history.pop_front();
        }
        self.history.push_back(envelope.clone());

        let topic_bit = domain as u32;
        for sub in self.subscribers.values_mut() {
            let topic_matches = (sub.topic_mask.0 & topic_bit) != 0;
            let target_matches = sub
                .target_filter
                .as_deref()
                .map(|t| t == target_session)
                .unwrap_or(true);
            if topic_matches && target_matches {
                if sub.queue.len() >= sub.capacity {
                    let _ = sub.queue.pop_front();
                    sub.dropped_count = sub.dropped_count.saturating_add(1);
                }
                sub.queue.push_back(envelope.clone());
            }
        }

        Ok(envelope)
    }

    /// Verb 2 (`get`): Reads the freshest record for `(target_session, key)`, returning
    /// `FactPayload::Unknown { reason: "stale" }` if `max_age_ms` is exceeded or `"unobserved"` if absent.
    #[must_use]
    pub fn get(
        &self,
        target_session: &str,
        key: &str,
        now_ms: u64,
        max_age_ms: Option<u64>,
    ) -> DataRecordEnvelope {
        let matching: Vec<&DataRecordEnvelope> = self
            .latest_by_provider
            .iter()
            .filter(|((ts, fk, _), _)| ts == target_session && fk == key)
            .map(|(_, env)| env)
            .collect();

        let Some(best) = matching
            .iter()
            .max_by_key(|e| (e.captured_at_ms, e.sequence))
        else {
            let unavail_reason = self
                .catalog_entries
                .iter()
                .find(|((ts, fk, _), _)| ts == target_session && fk == key)
                .and_then(|(_, d)| match &d.availability {
                    FactAvailability::Unavailable { reason } => Some(reason.clone()),
                    FactAvailability::Available => None,
                })
                .unwrap_or_else(|| "unobserved".to_string());
            return DataRecordEnvelope {
                key: key.to_string(),
                payload: FactPayload::Unknown {
                    reason: unavail_reason,
                },
                target_session: target_session.to_string(),
                source: "none".to_string(),
                sequence: 0,
                provider_sequence: 0,
                session_epoch: 0,
                captured_at_ms: 0,
                age_ms: now_ms,
                build_hash: String::new(),
                confidence: 0.0,
                namespace: RecordNamespace::Live,
                stated_conflict: None,
            };
        };

        let age_ms = now_ms.saturating_sub(best.captured_at_ms);
        if let Some(limit) = max_age_ms {
            if age_ms > limit {
                let mut stale = (*best).clone();
                stale.age_ms = age_ms;
                stale.payload = FactPayload::Unknown {
                    reason: format!("stale: age_ms={age_ms} > max_age_ms={limit}"),
                };
                return stale;
            }
        }

        let mut fresh = (*best).clone();
        fresh.age_ms = age_ms;
        fresh
    }

    /// Verb 3 (`sample`): Triggers or coalesces an on-demand collector sample so concurrent or
    /// back-to-back callers within `coalesce_window_ms` share one fresh record.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_coalesced<F>(
        &mut self,
        target_session: &str,
        provider_id: &str,
        session_epoch: u64,
        key: &str,
        now_ms: u64,
        coalesce_window_ms: u64,
        build_hash: &str,
        sampler: F,
    ) -> DataRecordEnvelope
    where
        F: FnOnce() -> Result<Value, String>,
    {
        let cache_key = (target_session.to_string(), key.to_string());
        if let Some((sampled_at, cached)) = self.last_sampled_ms.get(&cache_key) {
            if now_ms.saturating_sub(*sampled_at) <= coalesce_window_ms {
                let mut hit = cached.clone();
                hit.age_ms = now_ms.saturating_sub(hit.captured_at_ms);
                return hit;
            }
        }

        let next_prov_seq = self
            .watermarks
            .get(&ProviderEpochKey {
                target_session: target_session.to_string(),
                provider_id: provider_id.to_string(),
                session_epoch,
                key: key.to_string(),
            })
            .copied()
            .unwrap_or(0)
            .saturating_add(1);

        match sampler() {
            Ok(val) => match self.publish_collector_record(
                target_session,
                provider_id,
                session_epoch,
                next_prov_seq,
                key,
                val,
                now_ms,
                build_hash,
                1.0,
                RecordNamespace::Live,
            ) {
                Ok(env) => {
                    self.last_sampled_ms
                        .insert(cache_key, (now_ms, env.clone()));
                    env
                }
                Err(reason) => DataRecordEnvelope {
                    key: key.to_string(),
                    payload: FactPayload::Unknown { reason },
                    target_session: target_session.to_string(),
                    source: provider_id.to_string(),
                    sequence: 0,
                    provider_sequence: 0,
                    session_epoch,
                    captured_at_ms: now_ms,
                    age_ms: 0,
                    build_hash: build_hash.to_string(),
                    confidence: 0.0,
                    namespace: RecordNamespace::Live,
                    stated_conflict: None,
                },
            },
            Err(reason) => DataRecordEnvelope {
                key: key.to_string(),
                payload: FactPayload::Unknown { reason },
                target_session: target_session.to_string(),
                source: provider_id.to_string(),
                sequence: 0,
                provider_sequence: 0,
                session_epoch,
                captured_at_ms: now_ms,
                age_ms: 0,
                build_hash: build_hash.to_string(),
                confidence: 0.0,
                namespace: RecordNamespace::Live,
                stated_conflict: None,
            },
        }
    }

    /// Verb 4 (`subscribe`): Registers a bounded per-client subscription queue (`min capacity 1`).
    pub fn subscribe(
        &mut self,
        subscriber_id: &str,
        topic_mask: DataTopicMask,
        target_filter: Option<String>,
        queue_capacity: usize,
    ) {
        self.subscribers.insert(
            subscriber_id.to_string(),
            BoundedDataSubscriber {
                subscriber_id: subscriber_id.to_string(),
                topic_mask,
                target_filter,
                capacity: queue_capacity.max(1),
                queue: VecDeque::new(),
                dropped_count: 0,
            },
        );
    }

    /// Drains pending envelopes for `subscriber_id` along with cumulative `dropped_count`.
    pub fn drain_subscriber(
        &mut self,
        subscriber_id: &str,
    ) -> Result<SubscriberDrainBatch, String> {
        let Some(sub) = self.subscribers.get_mut(subscriber_id) else {
            return Err(format!("unknown subscriber '{subscriber_id}'"));
        };
        let records: Vec<DataRecordEnvelope> = sub.queue.drain(..).collect();
        Ok(SubscriberDrainBatch {
            subscriber_id: sub.subscriber_id.clone(),
            records,
            dropped_count: sub.dropped_count,
        })
    }

    /// Returns `true` if at least one active subscriber listens to `topic`.
    #[must_use]
    pub fn has_active_subscribers_for(&self, topic: DataTopic) -> bool {
        let bit = topic as u32;
        self.subscribers
            .values()
            .any(|s| (s.topic_mask.0 & bit) != 0)
    }

    /// Verb 5 (`since`): Returns all retained records with `sequence > after_sequence`.
    #[must_use]
    pub fn since(
        &self,
        after_sequence: u64,
        target_session_filter: Option<&str>,
    ) -> Vec<DataRecordEnvelope> {
        self.history
            .iter()
            .filter(|e| {
                e.sequence > after_sequence
                    && target_session_filter
                        .map(|t| e.target_session == t)
                        .unwrap_or(true)
            })
            .cloned()
            .collect()
    }
}

/// Lock-free read-only inspection of `<data_root>/resident-observations.sqlite` (WAL mode) so MCP,
/// CLI, and Studio readers can query `topics-latest` or `topics-since` even without pipe round-trips
/// or `operations/scheduler.lock` (`PROP-RESIDENT-RUNTIME-01` Phase 3).
pub fn query_resident_wal_readonly(
    data_root: &Path,
    command: &str,
    topic: Option<&str>,
    after_seq: Option<i64>,
) -> Result<Value, String> {
    let db_path = data_root.join("resident-observations.sqlite");
    if !db_path.exists() {
        return Err(format!(
            "resident WAL database not found at {}",
            db_path.display()
        ));
    }
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("open_readonly {}: {e}", db_path.display()))?;

    match command {
        "topics-latest" => {
            let topics: Vec<&str> = match topic {
                Some(t) if !t.trim().is_empty() => vec![t.trim()],
                _ => vec!["context", "resources", "actions", "governance"],
            };
            let mut out = serde_json::Map::new();
            for t in topics {
                let mut stmt = conn
                    .prepare(
                        "SELECT seq, epoch, store_seq, topic, revision, body
                         FROM topic_events
                         WHERE epoch = (SELECT MAX(id) FROM epochs) AND topic = ?1
                         ORDER BY seq DESC LIMIT 1",
                    )
                    .map_err(|e| e.to_string())?;
                let mut rows = stmt.query([t]).map_err(|e| e.to_string())?;
                if let Some(r) = rows.next().map_err(|e| e.to_string())? {
                    let raw: String = r.get(5).map_err(|e| e.to_string())?;
                    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    out.insert(
                        t.to_string(),
                        json!({
                            "seq": r.get::<_, i64>(0).unwrap_or(0),
                            "epoch": r.get::<_, i64>(1).unwrap_or(0),
                            "store_seq": r.get::<_, i64>(2).unwrap_or(0),
                            "topic": r.get::<_, String>(3).unwrap_or_default(),
                            "revision": r.get::<_, i64>(4).unwrap_or(0),
                            "payload": body,
                        }),
                    );
                } else {
                    out.insert(t.to_string(), Value::Null);
                }
            }
            Ok(json!({ "ok": true, "command": "topics-latest", "topics": out }))
        }
        "topics-since" => {
            let cursor = after_seq.unwrap_or(0).max(0);
            let mut stmt = conn
                .prepare(
                    "SELECT seq, epoch, store_seq, topic, revision, body
                     FROM topic_events
                     WHERE seq > ?1
                     ORDER BY seq ASC LIMIT 32",
                )
                .map_err(|e| e.to_string())?;
            let mut rows = stmt.query([cursor]).map_err(|e| e.to_string())?;
            let mut records = Vec::new();
            while let Some(r) = rows.next().map_err(|e| e.to_string())? {
                let raw: String = r.get(5).map_err(|e| e.to_string())?;
                let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                records.push(json!({
                    "seq": r.get::<_, i64>(0).unwrap_or(0),
                    "epoch": r.get::<_, i64>(1).unwrap_or(0),
                    "store_seq": r.get::<_, i64>(2).unwrap_or(0),
                    "topic": r.get::<_, String>(3).unwrap_or_default(),
                    "revision": r.get::<_, i64>(4).unwrap_or(0),
                    "payload": body,
                }));
            }
            Ok(
                json!({ "ok": true, "command": "topics-since", "after": cursor, "records": records }),
            )
        }
        other => Err(format!(
            "unsupported WAL query command '{other}'; expected topics-latest or topics-since"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn sample_descriptor(
        target: &str,
        key: &str,
        provider: &str,
        domain: DataTopic,
    ) -> CollectorFactDescriptor {
        CollectorFactDescriptor {
            key: key.to_string(),
            value_type: "f64".to_string(),
            unit: "ratio_0_1".to_string(),
            domain,
            target_session: target.to_string(),
            provider_id: provider.to_string(),
            relative_cost: 1,
            refresh_mode: CollectorRefreshMode::Continuous,
            required_permission: "Observe".to_string(),
            reviewed_builds: vec!["9138ed5c".to_string()],
            availability: FactAvailability::Unavailable {
                reason: "awaiting_first_sample".to_string(),
            },
        }
    }

    #[test]
    fn resident_plane_enforces_monotonic_sequences_conflict_visibility_staleness_coalescing_and_stalled_client_isolation(
    ) {
        let mut plane = ResidentDataPlane::new(64);
        plane.register_collector_fact(sample_descriptor(
            "mc:sess1",
            "vital.health_ratio",
            "roi_meter",
            DataTopic::Context,
        ));
        plane.register_collector_fact(sample_descriptor(
            "mc:sess1",
            "vital.health_ratio",
            "marionette_mem",
            DataTopic::Context,
        ));

        // Before publication, `get` returns Unknown("awaiting_first_sample"), never 0 or false.
        let unobs = plane.get("mc:sess1", "vital.health_ratio", 1_000, Some(500));
        assert_eq!(
            unobs.payload,
            FactPayload::Unknown {
                reason: "awaiting_first_sample".to_string()
            }
        );

        // Subscribe a healthy reader (cap 16) and a stalled reader (cap 2).
        let mask = DataTopicMask(DataTopic::Context as u32);
        plane.subscribe("healthy", mask, Some("mc:sess1".to_string()), 16);
        plane.subscribe("stalled", mask, Some("mc:sess1".to_string()), 2);

        let r1 = plane
            .publish_collector_record(
                "mc:sess1",
                "roi_meter",
                1,
                10,
                "vital.health_ratio",
                json!(0.80),
                1_000,
                "sha-mc",
                0.95,
                RecordNamespace::Live,
            )
            .expect("publish r1");
        assert_eq!(r1.sequence, 1);
        assert!(r1.stated_conflict.is_none());

        // Duplicate or older provider sequence in the same epoch is rejected and notifies nobody.
        assert!(plane
            .publish_collector_record(
                "mc:sess1",
                "roi_meter",
                1,
                10,
                "vital.health_ratio",
                json!(0.50),
                1_050,
                "sha-mc",
                0.95,
                RecordNamespace::Live,
            )
            .is_err());

        // Disagreeing second provider surfaces an explicit `stated_conflict`.
        let r2 = plane
            .publish_collector_record(
                "mc:sess1",
                "marionette_mem",
                1,
                1,
                "vital.health_ratio",
                json!(0.65),
                1_100,
                "sha-mc",
                1.0,
                RecordNamespace::Live,
            )
            .expect("publish r2");
        assert!(r2
            .stated_conflict
            .as_deref()
            .unwrap_or("")
            .contains("provider disagreement"));

        // Coalesced `sample`: two rapid calls within 100ms invoke the underlying collector once.
        let sample_invocations = Cell::new(0usize);
        let s1 = plane.sample_coalesced(
            "mc:sess1",
            "roi_meter",
            1,
            "vital.health_ratio",
            1_200,
            100,
            "sha-mc",
            || {
                sample_invocations.set(sample_invocations.get() + 1);
                Ok(json!(0.65))
            },
        );
        let s2 = plane.sample_coalesced(
            "mc:sess1",
            "roi_meter",
            1,
            "vital.health_ratio",
            1_250,
            100,
            "sha-mc",
            || {
                sample_invocations.set(sample_invocations.get() + 1);
                Ok(json!(0.99))
            },
        );
        assert_eq!(sample_invocations.get(), 1);
        assert_eq!(s1.sequence, s2.sequence);

        // `get` with tight max_age_ms returns Unknown("stale: ...") when record ages out.
        let stale = plane.get("mc:sess1", "vital.health_ratio", 2_500, Some(200));
        assert!(
            matches!(stale.payload, FactPayload::Unknown { ref reason } if reason.starts_with("stale:"))
        );

        // Stalled subscriber dropped 1 of the 3 published updates without slowing healthy subscriber.
        let healthy_batch = plane.drain_subscriber("healthy").expect("healthy");
        let stalled_batch = plane.drain_subscriber("stalled").expect("stalled");
        assert_eq!(healthy_batch.records.len(), 3);
        assert_eq!(healthy_batch.dropped_count, 0);
        assert_eq!(stalled_batch.records.len(), 2);
        assert_eq!(stalled_batch.dropped_count, 1);

        // `since(1)` returns the 2 subsequent records identically.
        let delta = plane.since(1, Some("mc:sess1"));
        assert_eq!(delta.len(), 2);
        assert_eq!(delta[0].sequence, 2);
        assert_eq!(delta[1].sequence, 3);

        // Lane 1 (`ArcSwap` wait-free) & Lane 2 (`rkyv` zero-copy) work with zero SQLite / pipes.
        let fast_handle = plane.kinetic_fast_lane_handle();
        let fast_snap = fast_handle.load();
        assert_eq!(fast_snap.last_frame_seq, 3);
        assert_eq!(fast_snap.active_card_id, "vital.health_ratio");

        let rkyv_bytes = plane
            .export_rkyv_telemetry_bytes("minecraft", "Observe", 1_250, 0xCAFE_BABE)
            .expect("rkyv bytes");
        let (ws, ts, meter, hash) =
            ResidentDataPlane::read_rkyv_packet_zero_copy(&rkyv_bytes).expect("rkyv zero-copy");
        assert_eq!(ws, "minecraft");
        assert_eq!(ts, 1_250);
        assert!((meter - 0.65).abs() < 1e-4);
        assert_eq!(hash, 0xCAFE_BABE);
    }
}
