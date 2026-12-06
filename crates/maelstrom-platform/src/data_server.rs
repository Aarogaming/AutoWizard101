//! `data_server`: Maelstrom's unified backend state, memory validation/defragmentation,
//! and live broadcast server.
//!
//! Pulls deduced + client-supplied data, validates fresh-run memory against client memory,
//! tracks shifts & defragments memory availability, and broadcasts mapped state snapshots
//! to in-process subscribers and optional local loopback consumers.

use std::collections::BTreeMap;
#[cfg(test)]
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use maelstrom_core::data_service::registry as data_registry;
use maelstrom_core::data_service::{
    ActionsDomainState, AdapterInternalSnapshot, CategorizedDataSnapshot, CategorizedDataStore,
    ContextDomainState, DataIngestionReceipt, DataTopic, DataTopicMask, GovernanceDomainState,
    IntentDomainState, KnowledgeDomainState, ModuleRegistry, ObservationIdentity, RegistryError,
    Resolution, ResourcesDomainState,
};
#[cfg(feature = "w101-builtin")]
use maelstrom_core::maelstrom_vm::MemoryBlockDescriptor;
use maelstrom_core::maelstrom_vm::{
    AvailableDataManifest, ClientMemorySample, MapRouter, MemoryMapRegistry,
    MemoryValidationReport, RecoveryMonitor, RecoveryPhase, WrapperCyclePhase,
};
use maelstrom_reflex::CaptureServiceStats;
#[cfg(feature = "w101-builtin")]
use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;
#[cfg(feature = "w101-builtin")]
use maelstrom_w101::world_topology_pack::WorldTopologyPack;
use serde::{Deserialize, Serialize};

/// Live world & automation payload broadcast by Maelstrom's central data server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BroadcastSnapshot {
    pub run_id: u64,
    pub sequence: u64,
    pub timestamp_ms: f64,
    pub zone: String,
    pub position: Option<[f64; 3]>,
    pub in_combat: bool,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub potions: u32,
    pub recovery_phase: RecoveryPhase,
    pub recovery_active: bool,
    pub active_activity: Option<String>,
    pub cycle_phase: WrapperCyclePhase,
    pub rounds_completed: u32,
    pub active_destination: Option<String>,
    pub capture_frames_ingested: u64,
    pub capture_grid_panes_delivered: u64,
    pub last_memory_report: Option<MemoryValidationReport>,
    pub available_data: AvailableDataManifest,
    pub derived_facts: BTreeMap<String, String>,
}

impl BroadcastSnapshot {
    pub fn empty(run_id: u64, available_data: AvailableDataManifest) -> Self {
        Self {
            run_id,
            sequence: 0,
            timestamp_ms: 0.0,
            zone: "Unknown".to_string(),
            position: None,
            in_combat: false,
            health_ratio: None,
            mana_ratio: None,
            potions: 0,
            recovery_phase: RecoveryPhase::IdleVerified,
            recovery_active: false,
            active_activity: None,
            cycle_phase: WrapperCyclePhase::Idle,
            rounds_completed: 0,
            active_destination: None,
            capture_frames_ingested: 0,
            capture_grid_panes_delivered: 0,
            last_memory_report: None,
            available_data,
            derived_facts: BTreeMap::new(),
        }
    }
}

/// Central Maelstrom backend server housing client memory descriptors, shift/defrag validation,
/// derived telemetry aggregation, and non-blocking pub/sub broadcast.
#[derive(Debug)]
pub struct MaelstromDataServer {
    pub memory_registry: MemoryMapRegistry,
    pub router: MapRouter,
    pub categorized: CategorizedDataStore,
    latest: BroadcastSnapshot,
    subscribers: Vec<Sender<BroadcastSnapshot>>,
    topic_subscribers: Vec<(u64, DataTopicMask, Sender<CategorizedDataSnapshot>)>,
    next_topic_subscriber_id: u64,
    sequence: u64,
}

impl Default for MaelstromDataServer {
    fn default() -> Self {
        #[cfg(feature = "w101-builtin")]
        {
            Self::new_w101_default("")
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            Self::new("")
        }
    }
}

impl MaelstromDataServer {
    pub fn new(expected_build_hash: impl Into<String>) -> Self {
        let registry = MemoryMapRegistry::new(expected_build_hash);
        let manifest = registry.manifest();
        // A one-entry stack into an empty registry cannot conflict; a test pins its presence.
        let categorized =
            CategorizedDataStore::with_modules(&[&data_registry::REGISTRY]).unwrap_or_default();
        Self {
            memory_registry: registry,
            router: MapRouter::new(),
            categorized,
            latest: BroadcastSnapshot::empty(0, manifest),
            subscribers: Vec::new(),
            topic_subscribers: Vec::new(),
            next_topic_subscriber_id: 1,
            sequence: 0,
        }
    }

    /// Creates a Maelstrom server pre-seeded with Wizard101 canonical memory/deducible
    /// descriptors so every fresh run can immediately verify shifts and defragment dead slots.
    #[cfg(feature = "w101-builtin")]
    pub fn new_w101_default(expected_build_hash: impl Into<String>) -> Self {
        let build = expected_build_hash.into();
        let mut srv = Self::new(build.clone());
        let seed_blocks = [
            ("w101.ui_tree_root", "hook", 0x0, 0x0, 64, false, 10),
            ("w101.client_pose", "memory", 0x0, 0x10, 24, false, 9),
            ("w101.combat_duel_state", "hybrid", 0x0, 0x20, 64, true, 8),
            ("w101.combat_hand", "hybrid", 0x0, 0x30, 128, true, 8),
            ("w101.vitals_globes", "hybrid", 0x0, 0x40, 16, true, 7),
            ("w101.zone_banner", "hybrid", 0x0, 0x50, 64, true, 6),
        ];
        for (id, kind, base, offset, len, deducible, prio) in seed_blocks {
            srv.memory_registry.register_block(MemoryBlockDescriptor {
                block_id: id.to_string(),
                region_kind: kind.to_string(),
                expected_base: base,
                current_base: base,
                pointer_offset: offset,
                byte_len: len,
                build_hash: build.clone(),
                readable: deducible,
                deducible_fallback: deducible,
                priority: prio,
                last_verified_ms: 0.0,
            });
        }
        srv.latest.available_data = srv.memory_registry.manifest();
        // All or nothing: a conflict leaves the W101 capabilities unresolvable, which a test pins.
        let _ = srv.register_modules(maelstrom_w101::module_registries::STACK);

        let topo = WorldTopologyPack::w101_default();
        let combat = CombatKnowledgePack::w101_default();
        let _ = srv.categorized.publish_knowledge(KnowledgeDomainState {
            game_id: "wizard101".to_string(),
            pack_version: 1,
            world_topology_json: serde_json::to_string(&topo).ok(),
            combat_knowledge_json: serde_json::to_string(&combat).ok(),
            anchor_count: topo.anchors.len() as u32,
            ..Default::default()
        });
        let _ = srv.categorized.publish_governance(GovernanceDomainState {
            allow_backend_memory_reads: true,
            allow_backend_hooks: true,
            snack_feeding_authorized: false,
            ..Default::default()
        });

        srv
    }

    /// Dynamically loads `world_topology.json` and `combat_knowledge.json` from any game pack
    /// directory (`games/<slug>/`) and publishes them into [`KnowledgeDomainState`] without
    /// requiring any compile-time game-crate dependency (Stage 3b of `maelstrom-w101` extraction).
    ///
    /// Returns `(loaded_world_topology, loaded_combat_knowledge, anchor_count)`.
    pub fn load_workspace_knowledge_dir(
        &mut self,
        game_id: &str,
        ws_dir: &std::path::Path,
    ) -> Result<(bool, bool, u32), String> {
        let topo_path = ws_dir.join("world_topology.json");
        let combat_path = ws_dir.join("combat_knowledge.json");

        let mut world_topology_json = None;
        let mut anchor_count: u32 = 0;
        if topo_path.exists() {
            let raw = std::fs::read_to_string(&topo_path)
                .map_err(|e| format!("read '{}': {e}", topo_path.display()))?;
            let val: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", topo_path.display()))?;
            if let Some(anchors) = val.get("anchors") {
                anchor_count = anchors
                    .as_array()
                    .map(|a| a.len())
                    .or_else(|| anchors.as_object().map(|m| m.len()))
                    .unwrap_or(0) as u32;
            }
            world_topology_json = Some(raw);
        }

        let mut combat_knowledge_json = None;
        if combat_path.exists() {
            let raw = std::fs::read_to_string(&combat_path)
                .map_err(|e| format!("read '{}': {e}", combat_path.display()))?;
            let _: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", combat_path.display()))?;
            combat_knowledge_json = Some(raw);
        }

        let quest_anchors_path = ws_dir.join("quest_anchors.json");
        let mut quest_anchors_json = None;
        if quest_anchors_path.exists() {
            let raw = std::fs::read_to_string(&quest_anchors_path)
                .map_err(|e| format!("read '{}': {e}", quest_anchors_path.display()))?;
            let _: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", quest_anchors_path.display()))?;
            quest_anchors_json = Some(raw);
        }

        let activity_catalog_path = ws_dir.join("activity_catalog.json");
        let mut activity_catalog_json = None;
        if activity_catalog_path.exists() {
            let raw = std::fs::read_to_string(&activity_catalog_path)
                .map_err(|e| format!("read '{}': {e}", activity_catalog_path.display()))?;
            let _: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", activity_catalog_path.display()))?;
            activity_catalog_json = Some(raw);
        }

        let fishing_catalog_path = ws_dir.join("fishing_catalog.json");
        let mut fishing_catalog_json = None;
        if fishing_catalog_path.exists() {
            let raw = std::fs::read_to_string(&fishing_catalog_path)
                .map_err(|e| format!("read '{}': {e}", fishing_catalog_path.display()))?;
            let _: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", fishing_catalog_path.display()))?;
            fishing_catalog_json = Some(raw);
        }

        let pet_chest_path = ws_dir.join("pet_and_chest_catalog.json");
        let mut pet_and_chest_catalog_json = None;
        if pet_chest_path.exists() {
            let raw = std::fs::read_to_string(&pet_chest_path)
                .map_err(|e| format!("read '{}': {e}", pet_chest_path.display()))?;
            let _: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", pet_chest_path.display()))?;
            pet_and_chest_catalog_json = Some(raw);
        }

        let gardening_bazaar_path = ws_dir.join("gardening_and_bazaar_catalog.json");
        let mut gardening_and_bazaar_catalog_json = None;
        if gardening_bazaar_path.exists() {
            let raw = std::fs::read_to_string(&gardening_bazaar_path)
                .map_err(|e| format!("read '{}': {e}", gardening_bazaar_path.display()))?;
            let _: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse '{}': {e}", gardening_bazaar_path.display()))?;
            gardening_and_bazaar_catalog_json = Some(raw);
        }

        let loaded = (
            world_topology_json.is_some(),
            combat_knowledge_json.is_some(),
        );
        let any_table_loaded = loaded.0
            || loaded.1
            || quest_anchors_json.is_some()
            || activity_catalog_json.is_some()
            || fishing_catalog_json.is_some()
            || pet_and_chest_catalog_json.is_some()
            || gardening_and_bazaar_catalog_json.is_some();
        if any_table_loaded {
            let _ = self.categorized.publish_knowledge(KnowledgeDomainState {
                game_id: game_id.to_string(),
                pack_version: 1,
                world_topology_json,
                combat_knowledge_json,
                quest_anchors_json,
                activity_catalog_json,
                fishing_catalog_json,
                pet_and_chest_catalog_json,
                gardening_and_bazaar_catalog_json,
                anchor_count,
                ..Default::default()
            });
            let _ = self.notify_topic_subscribers(DataTopicMask::from_topic(DataTopic::Knowledge));
        } else if ws_dir.is_dir() && self.categorized.knowledge().game_id != game_id {
            // Switching to a different valid workspace that has no knowledge tables (e.g.
            // `dodge` or `minecraft`) must clear the previous game's knowledge rather than
            // leaving another game's topology/combat pack active.
            let _ = self.categorized.publish_knowledge(KnowledgeDomainState {
                game_id: game_id.to_string(),
                pack_version: 1,
                ..Default::default()
            });
            let _ = self.notify_topic_subscribers(DataTopicMask::from_topic(DataTopic::Knowledge));
        }
        Ok((loaded.0, loaded.1, anchor_count))
    }

    /// Validates client memory on every fresh run, records shifts, defragments available
    /// slots, updates `available_data`, and broadcasts the validation event.
    pub fn validate_fresh_run(
        &mut self,
        now_ms: f64,
        sample: &ClientMemorySample,
    ) -> MemoryValidationReport {
        if self.memory_registry.expected_build_hash.is_empty() && !sample.image_hash.is_empty() {
            self.memory_registry.expected_build_hash = sample.image_hash.clone();
            for slot in &mut self.memory_registry.slots {
                if let Some(b) = slot.as_mut() {
                    if b.build_hash.is_empty() {
                        b.build_hash = sample.image_hash.clone();
                    }
                }
            }
        }
        let report = self.memory_registry.validate_fresh_run(now_ms, sample);
        self.latest.run_id = report.fresh_run_id;
        self.latest.last_memory_report = Some(report.clone());
        self.latest.available_data = self.memory_registry.manifest();
        self.broadcast_current(now_ms);
        report
    }

    pub fn subscribe(&mut self) -> Receiver<BroadcastSnapshot> {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(self.latest.clone());
        self.subscribers.push(tx);
        rx
    }

    pub fn subscribe_topics(&mut self, mask: DataTopicMask) -> Receiver<CategorizedDataSnapshot> {
        self.subscribe_topics_with_id(mask).1
    }

    /// Registers a topic subscriber and returns `(registration_id, receiver)` so callers such
    /// as pipe-managed subscribers can prune the registration synchronously on unsubscribe
    /// without waiting for the next publish to observe a closed channel.
    pub fn subscribe_topics_with_id(
        &mut self,
        mask: DataTopicMask,
    ) -> (u64, Receiver<CategorizedDataSnapshot>) {
        let clamped = DataTopicMask::from_u32(mask.0);
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(self.categorized.snapshot_filtered(clamped));
        let id = self.next_topic_subscriber_id;
        self.next_topic_subscriber_id = self.next_topic_subscriber_id.saturating_add(1);
        self.topic_subscribers.push((id, clamped, tx));
        (id, rx)
    }

    /// Synchronously removes a topic subscriber by registration ID returned from
    /// [`Self::subscribe_topics_with_id`], ensuring [`Self::topic_subscriber_count`] reflects
    /// the unsubscribe immediately before any subsequent publish.
    pub fn unsubscribe_topic_subscriber(&mut self, registration_id: u64) -> bool {
        let before = self.topic_subscribers.len();
        self.topic_subscribers
            .retain(|(id, _, _)| *id != registration_id);
        self.topic_subscribers.len() < before
    }

    /// Stacks module registries into the master registry and tells `Actions` subscribers.
    pub fn register_modules(
        &mut self,
        stack: &[&'static ModuleRegistry],
    ) -> Result<u64, RegistryError> {
        let revision = self.categorized.register_modules(stack)?;
        let _ = self.notify_topic_subscribers(DataTopicMask::from_topic(DataTopic::Actions));
        Ok(revision)
    }

    /// Resolves a capability and subscribes its caller to exactly the topics that call needs,
    /// so the caller never names the providing module. `None` when nothing provides it.
    pub fn subscribe_capability(
        &mut self,
        capability: &str,
    ) -> Option<(Resolution, u64, Receiver<CategorizedDataSnapshot>)> {
        let found = self.categorized.modules().resolve(capability)?;
        let (id, receiver) = self.subscribe_topics_with_id(found.call.subscription());
        Some((found, id, receiver))
    }

    pub fn publish_domain_json(&mut self, topic_bit: u32, json: &str) -> Result<u64, String> {
        let (rev, _) = self.publish_domain_json_with_delivery(topic_bit, json)?;
        Ok(rev)
    }

    /// Publishes one JSON-encoded domain payload, notifies all matching topic subscribers, and
    /// returns `(new_domain_revision, subscribers_notified)`.
    pub fn publish_domain_json_with_delivery(
        &mut self,
        topic_bit: u32,
        json: &str,
    ) -> Result<(u64, usize), String> {
        let rev = match topic_bit {
            bit if bit == DataTopic::Context as u32 => {
                let next: ContextDomainState =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                self.categorized.publish_context(next)
            }
            bit if bit == DataTopic::Knowledge as u32 => {
                let next: KnowledgeDomainState =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                self.categorized.publish_knowledge(next)
            }
            bit if bit == DataTopic::Intent as u32 => {
                let next: IntentDomainState =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                self.categorized.publish_intent(next)
            }
            bit if bit == DataTopic::Resources as u32 => {
                let next: ResourcesDomainState =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                self.categorized.publish_resources(next)
            }
            bit if bit == DataTopic::Actions as u32 => {
                let next: ActionsDomainState =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                self.categorized.publish_actions(next)
            }
            bit if bit == DataTopic::Governance as u32 => {
                let next: GovernanceDomainState =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                self.categorized.publish_governance(next)
            }
            _ => return Err(format!("invalid DataTopic bit: {}", topic_bit)),
        };

        let notified = self.notify_topic_subscribers(DataTopicMask::from_u32(topic_bit));
        Ok((rev, notified))
    }

    /// Returns the number of registered topic subscribers whose mask intersects `mask`.
    pub fn topic_subscriber_count(&self, mask: DataTopicMask) -> usize {
        let clamped = DataTopicMask::from_u32(mask.0);
        self.topic_subscribers
            .iter()
            .filter(|(_, sub_mask, _)| sub_mask.intersects(clamped))
            .count()
    }

    /// Ingests a validated, timestamped [`AdapterInternalSnapshot`] into the `Context` domain,
    /// delivers it to all active `DataTopic::Context` subscribers, updates the legacy broadcast
    /// mirror, and returns a [`DataIngestionReceipt`] carrying the exact [`ObservationIdentity`]
    /// and tri-state `observed_booleans` for downstream subscriber readback matching.
    ///
    /// Fails closed before mutating any state or notifying subscribers if `snapshot.validate()`
    /// fails (for example, missing timestamp, blank identity, or an absent provider attempting
    /// to fabricate an observed boolean instead of preserving `None`).
    pub fn ingest_adapter_snapshot(
        &mut self,
        snapshot: AdapterInternalSnapshot,
    ) -> Result<DataIngestionReceipt, String> {
        let prev_res_rev = self.categorized.resources().revision;
        let context_revision = self.categorized.ingest_adapter_snapshot(&snapshot)?;
        let observed_booleans = self.categorized.context().observed_booleans;
        let ui_node_count = self.categorized.context().ui_node_count;

        self.latest.zone = self.categorized.context().zone.clone();
        self.latest.position = self.categorized.context().position;
        self.latest.in_combat = self.categorized.context().in_combat;
        self.latest.derived_facts.insert(
            "observation_id".to_string(),
            snapshot.identity.observation_id.clone(),
        );
        self.latest.derived_facts.insert(
            "provider_id".to_string(),
            snapshot.identity.provider_id.clone(),
        );
        self.latest.derived_facts.insert(
            "provider_present".to_string(),
            snapshot.identity.provider_present.to_string(),
        );
        self.latest
            .derived_facts
            .insert("ui_node_count".to_string(), ui_node_count.to_string());

        let mut changed = DataTopicMask::from_topic(DataTopic::Context);
        if self.categorized.resources().revision != prev_res_rev {
            self.latest.health_ratio = self.categorized.resources().observed_vitals.health_ratio;
            self.latest.mana_ratio = self.categorized.resources().observed_vitals.mana_ratio;
            changed = changed.union(DataTopicMask::from_topic(DataTopic::Resources));
        }
        let subscribers_notified = self.notify_topic_subscribers(changed);
        self.broadcast_current(snapshot.identity.captured_ms as f64);

        Ok(DataIngestionReceipt {
            identity: snapshot.identity,
            context_revision,
            server_sequence: self.sequence,
            observed_booleans,
            ui_node_count,
            subscribers_notified,
        })
    }

    /// Non-clobbering per-provider ingestion into `Context`: merges observed fields from
    /// sibling providers for the same target (via `CategorizedDataStore::ingest_provider_patch`),
    /// notifies `DataTopic::Context` (and `DataTopic::Resources` if clearing the last live
    /// provider also cleared `observed_vitals`), updates the broadcast mirror, and returns a
    /// [`DataIngestionReceipt`].
    pub fn ingest_provider_patch(
        &mut self,
        snapshot: AdapterInternalSnapshot,
    ) -> Result<DataIngestionReceipt, String> {
        let prev_res_rev = self.categorized.resources().revision;
        let context_revision = self.categorized.ingest_provider_patch(&snapshot)?;
        let observed_booleans = self.categorized.context().observed_booleans;
        let ui_node_count = self.categorized.context().ui_node_count;

        self.latest.zone = self.categorized.context().zone.clone();
        self.latest.position = self.categorized.context().position;
        self.latest.in_combat = self.categorized.context().in_combat;
        self.latest.derived_facts.insert(
            "observation_id".to_string(),
            snapshot.identity.observation_id.clone(),
        );
        self.latest.derived_facts.insert(
            "provider_id".to_string(),
            snapshot.identity.provider_id.clone(),
        );
        self.latest.derived_facts.insert(
            "provider_present".to_string(),
            snapshot.identity.provider_present.to_string(),
        );
        self.latest
            .derived_facts
            .insert("ui_node_count".to_string(), ui_node_count.to_string());

        let mut changed = DataTopicMask::from_topic(DataTopic::Context);
        if self.categorized.resources().revision != prev_res_rev {
            self.latest.health_ratio = self.categorized.resources().observed_vitals.health_ratio;
            self.latest.mana_ratio = self.categorized.resources().observed_vitals.mana_ratio;
            changed = changed.union(DataTopicMask::from_topic(DataTopic::Resources));
        }
        let subscribers_notified = self.notify_topic_subscribers(changed);
        self.broadcast_current(snapshot.identity.captured_ms as f64);

        Ok(DataIngestionReceipt {
            identity: snapshot.identity,
            context_revision,
            server_sequence: self.sequence,
            observed_booleans,
            ui_node_count,
            subscribers_notified,
        })
    }

    /// Publishes tri-state observed HUD vitals (`Some(0.0..=1.0)` when measured, `None` when
    /// unobserved or after HUD disappearance) into `DataTopic::Resources`, notifies active
    /// `Resources` subscribers, and broadcasts immediately to legacy [`BroadcastSnapshot`]
    /// subscribers.
    pub fn publish_observed_vitals(
        &mut self,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        energy_ratio: Option<f64>,
    ) -> u64 {
        self.publish_observed_vitals_with_identity(None, health_ratio, mana_ratio, energy_ratio)
    }

    /// Publishes tri-state observed HUD vitals paired with an optional [`ObservationIdentity`],
    /// notifies `DataTopic::Resources` subscribers, and broadcasts immediately to legacy
    /// [`BroadcastSnapshot`] subscribers.
    pub fn publish_observed_vitals_with_identity(
        &mut self,
        identity: Option<ObservationIdentity>,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        energy_ratio: Option<f64>,
    ) -> u64 {
        let now_ms = identity
            .as_ref()
            .map(|id| id.captured_ms as f64)
            .unwrap_or(self.latest.timestamp_ms);
        let rev = self.categorized.publish_observed_vitals_with_identity(
            identity,
            health_ratio,
            mana_ratio,
            energy_ratio,
        );
        let vitals = self.categorized.resources().observed_vitals;
        self.latest.health_ratio = vitals.health_ratio;
        self.latest.mana_ratio = vitals.mana_ratio;
        let _ = self.notify_topic_subscribers(DataTopicMask::from_topic(DataTopic::Resources));
        self.broadcast_current(now_ms);
        rev
    }

    pub fn snapshot_domains_json(&self, topic_mask: u32) -> String {
        let snap = self
            .categorized
            .snapshot_filtered(DataTopicMask::from_u32(topic_mask));
        serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn subscriber_count(&self) -> usize {
        self.subscribers.len()
    }

    pub fn latest_snapshot(&self) -> &BroadcastSnapshot {
        &self.latest
    }

    /// Updates server state from the active runtime, capture service, recovery monitor,
    /// and mapped/deducible facts, then fans out to all live subscribers cleanly.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_tick(
        &mut self,
        now_ms: f64,
        zone: impl Into<String>,
        position: Option<[f64; 3]>,
        in_combat: bool,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        potions: u32,
        recovery: &RecoveryMonitor,
        active_activity: Option<String>,
        cycle_phase: WrapperCyclePhase,
        rounds_completed: u32,
        active_destination: Option<String>,
        capture_stats: CaptureServiceStats,
        extra_facts: BTreeMap<String, String>,
    ) -> &BroadcastSnapshot {
        self.latest.zone = zone.into();
        self.latest.position = position;
        self.latest.in_combat = in_combat;
        self.latest.health_ratio = health_ratio;
        self.latest.mana_ratio = mana_ratio;
        self.latest.potions = potions;
        self.latest.recovery_phase = recovery.phase;
        self.latest.recovery_active = recovery.is_active();
        self.latest.active_activity = active_activity;
        self.latest.cycle_phase = cycle_phase;
        self.latest.rounds_completed = rounds_completed;
        self.latest.active_destination = active_destination;
        self.latest.capture_frames_ingested = capture_stats.frames_ingested;
        self.latest.capture_grid_panes_delivered = capture_stats.grid_panes_delivered;
        self.latest.available_data = self.memory_registry.manifest();
        self.latest.derived_facts = extra_facts;

        let mut ctx = self.categorized.context().clone();
        ctx.observed_ms = now_ms;
        ctx.zone = self.latest.zone.clone();
        ctx.position = position;
        ctx.in_combat = in_combat;
        ctx.observed_booleans.in_combat = Some(in_combat);
        if let Some(loading) = self
            .latest
            .derived_facts
            .get("is_loading")
            .and_then(|s| s.parse::<bool>().ok())
        {
            ctx.loading = loading;
            ctx.observed_booleans.loading = Some(loading);
        }
        if let Some(prompt) = self.latest.derived_facts.get("ui_tree_prompt") {
            ctx.active_ui_prompt = Some(prompt.clone());
        }
        let _ = self.categorized.publish_context(ctx);

        let mut res = self.categorized.resources().clone();
        if let Some(hr) = health_ratio {
            res.health_ratio = hr;
        }
        if let Some(mr) = mana_ratio {
            res.mana_ratio = mr;
        }
        res.potions = potions;
        if let Some(home_ready) = self
            .latest
            .derived_facts
            .get("timers.home_teleport_ready")
            .and_then(|s| s.parse::<bool>().ok())
        {
            res.home_teleport_ready = home_ready;
        }
        if let Some(commons_ready) = self
            .latest
            .derived_facts
            .get("timers.commons_teleport_ready")
            .and_then(|s| s.parse::<bool>().ok())
        {
            res.commons_teleport_ready = commons_ready;
        }
        if let Some(sigil_sec) = self
            .latest
            .derived_facts
            .get("timers.sigil_remaining_sec")
            .and_then(|s| s.parse::<f64>().ok())
        {
            res.sigil_remaining_sec = sigil_sec;
        }
        let _ = self.categorized.publish_resources(res);

        let mut act = self.categorized.actions().clone();
        act.active_action_kind = self.latest.active_activity.clone();
        act.active_target_id = self.latest.active_destination.clone();
        let _ = self.categorized.publish_actions(act);

        let mut gov = self.categorized.governance().clone();
        gov.recovery_required = recovery.is_active();
        gov.recovery_phase = format!("{:?}", recovery.phase);
        let _ = self.categorized.publish_governance(gov);

        let tick_mask = DataTopicMask::from_topic(DataTopic::Context)
            .union(DataTopicMask::from_topic(DataTopic::Resources))
            .union(DataTopicMask::from_topic(DataTopic::Actions))
            .union(DataTopicMask::from_topic(DataTopic::Governance));
        let _ = self.notify_topic_subscribers(tick_mask);

        self.broadcast_current(now_ms);
        &self.latest
    }

    pub fn latest_json(&self) -> String {
        serde_json::to_string(&self.latest).unwrap_or_else(|_| "{}".to_string())
    }

    fn broadcast_current(&mut self, now_ms: f64) {
        self.sequence += 1;
        self.latest.sequence = self.sequence;
        self.latest.timestamp_ms = now_ms;
        self.subscribers
            .retain(|tx| tx.send(self.latest.clone()).is_ok());
    }

    fn notify_topic_subscribers(&mut self, changed_mask: DataTopicMask) -> usize {
        let store = &self.categorized;
        let mut notified = 0usize;
        self.topic_subscribers.retain(|(_, sub_mask, tx)| {
            if sub_mask.intersects(changed_mask) {
                let delivered = tx.send(store.snapshot_filtered(*sub_mask)).is_ok();
                if delivered {
                    notified = notified.saturating_add(1);
                }
                delivered
            } else {
                true
            }
        });
        notified
    }
}

/// Optional loopback JSON-line server (`127.0.0.1:<port>`) allowing external hosts
/// (such as C# `ProjectMaelstrom` or local inspectors) to pull mapped snapshots cleanly.
/// Maximum bytes read for one single-line loopback broadcast query so a stalled or abusive local
/// client cannot stall or exhaust memory on the accept loop.
const MAX_LOOPBACK_QUERY_BYTES: u64 = 256;
/// Bounded socket write timeout (`ms`) for single-line loopback broadcast replies.
const LOOPBACK_IO_TIMEOUT_MS: u64 = 50;
/// Non-blocking poll interval (`ms`) while reading a single loopback query line.
const LOOPBACK_READ_POLL_STEP_MS: u64 = 5;
/// Maximum empty polls (about `10 * 5 ms = 50 ms` of waiting, more where timers are coarse) before
/// a stalled local client is refused. This bounds each stall; clients are still served one at a
/// time, so several stalled ones add up (`P-22`).
const LOOPBACK_READ_MAX_POLL_STEPS: usize = 10;

fn parse_strict_loopback_addr(bind_addr: &str) -> std::io::Result<SocketAddr> {
    let addr: SocketAddr = bind_addr.parse().map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("invalid loopback bind address '{bind_addr}': {e}"),
        )
    })?;
    if !addr.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("refusing non-loopback broadcast bind address '{addr}' (PROP-SEC-01)"),
        ));
    }
    Ok(addr)
}

/// Reads at most [`MAX_LOOPBACK_QUERY_BYTES`] of a single query line from `stream`, invoking
/// `on_wait` on each empty poll so the broadcast worker keeps draining topic updates (`P-22`).
/// A client that sends no newline or EOF within the poll budget is refused with
/// `Err("query-timeout")`; its partial line is never executed. The stream is returned in blocking
/// mode with a bounded write timeout on every path, ready for the reply.
fn read_bounded_loopback_line<F: FnMut()>(
    stream: &mut std::net::TcpStream,
    on_wait: F,
) -> Result<String, &'static str> {
    let _ = stream.set_nonblocking(true);
    let line = poll_loopback_line(stream, on_wait);
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(LOOPBACK_IO_TIMEOUT_MS)));
    line
}

fn poll_loopback_line<F: FnMut()>(
    stream: &mut std::net::TcpStream,
    mut on_wait: F,
) -> Result<String, &'static str> {
    let max_bytes = MAX_LOOPBACK_QUERY_BYTES as usize;
    let mut buf = Vec::with_capacity(64);
    let mut chunk = [0u8; 64];
    let mut waits = 0usize;

    loop {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let read_len = remaining.min(chunk.len());
        match stream.read(&mut chunk[..read_len]) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.contains(&b'\n') {
                    break;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                on_wait();
                if waits >= LOOPBACK_READ_MAX_POLL_STEPS {
                    return Err("query-timeout");
                }
                waits += 1;
                thread::sleep(Duration::from_millis(LOOPBACK_READ_POLL_STEP_MS));
            }
            Err(_) => return Err("query-read-error"),
        }
    }

    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// The one-line refusal a loopback client receives instead of data.
fn loopback_refusal(code: &str) -> String {
    serde_json::json!({ "ok": false, "error": code }).to_string()
}

/// A resources change republishes the whole domain, boot defaults included (audit E-017a), and
/// nothing records which fields a provider set. For the read-only endpoints, fields still at their
/// default are omitted, and the legacy vital ratios always are: `observed_vitals` is the measured
/// reading.
pub(crate) fn omit_unobserved_resource_fields(val: &mut serde_json::Value) -> Result<(), String> {
    let Some(obj) = val.as_object_mut() else {
        return Ok(());
    };
    let defaults =
        serde_json::to_value(ResourcesDomainState::default()).map_err(|e| e.to_string())?;
    obj.retain(|key, value| match key.as_str() {
        "revision" | "observed_vitals" | "observation_identity" => true,
        "health_ratio" | "mana_ratio" => false,
        _ => defaults.get(key) != Some(&*value),
    });
    Ok(())
}

#[derive(Default)]
struct BroadcastTopicMirror {
    sequence: u64,
    baseline_revisions: [u64; 6],
    live_domains: [Option<(u64, serde_json::Value)>; 6],
}

impl BroadcastTopicMirror {
    const TOPICS: [(DataTopic, &'static str); 6] = [
        (DataTopic::Context, "context"),
        (DataTopic::Knowledge, "knowledge"),
        (DataTopic::Intent, "intent"),
        (DataTopic::Resources, "resources"),
        (DataTopic::Actions, "actions"),
        (DataTopic::Governance, "governance"),
    ];

    fn seed(&mut self, initial: &CategorizedDataSnapshot) {
        self.sequence = initial.sequence;
        let Ok(val) = serde_json::to_value(initial) else {
            return;
        };
        for (idx, (_, name)) in Self::TOPICS.iter().enumerate() {
            if let Some(rev) = val[*name]["revision"].as_u64() {
                self.baseline_revisions[idx] = self.baseline_revisions[idx].max(rev);
            }
        }
    }

    fn apply(&mut self, snap: CategorizedDataSnapshot) {
        self.sequence = self.sequence.max(snap.sequence);
        let Ok(mut val) = serde_json::to_value(&snap) else {
            return;
        };
        for (idx, (_, name)) in Self::TOPICS.iter().enumerate() {
            let Some(mut domain_val) = val.get_mut(*name).map(serde_json::Value::take) else {
                continue;
            };
            if !domain_val.is_object() {
                continue;
            }
            let Some(rev) = domain_val["revision"].as_u64() else {
                continue;
            };
            let current_rev = self.live_domains[idx]
                .as_ref()
                .map_or(self.baseline_revisions[idx], |(r, _)| *r);
            if rev <= current_rev {
                continue;
            }
            // A context without an identity (a replayed recording, or a cleared one) is not an
            // observation, and it withdraws the live one it replaced.
            if *name == "context" && domain_val["observation_identity"].is_null() {
                self.live_domains[idx] = None;
                self.baseline_revisions[idx] = rev;
                continue;
            }
            if *name == "resources" && omit_unobserved_resource_fields(&mut domain_val).is_err() {
                continue;
            }
            self.live_domains[idx] = Some((rev, domain_val));
        }
    }

    fn render_domains(&self, mask: DataTopicMask) -> String {
        let mut out = serde_json::Map::new();
        out.insert("ok".into(), serde_json::json!(true));
        out.insert("read_only".into(), serde_json::json!(true));
        out.insert("sequence".into(), serde_json::json!(self.sequence));
        out.insert("topic_mask".into(), serde_json::json!(mask.0));
        for (idx, (topic, name)) in Self::TOPICS.iter().enumerate() {
            if mask.intersects(DataTopicMask::from_topic(*topic)) {
                if let Some((_, payload)) = &self.live_domains[idx] {
                    out.insert((*name).to_string(), payload.clone());
                }
            }
        }
        serde_json::Value::Object(out).to_string()
    }

    fn render_status(&self) -> String {
        let observed: Vec<&str> = Self::TOPICS
            .iter()
            .enumerate()
            .filter_map(|(idx, (_, name))| self.live_domains[idx].as_ref().map(|_| *name))
            .collect();
        serde_json::json!({
            "ok": true,
            "read_only": true,
            "sequence": self.sequence,
            "observed_topics": observed,
        })
        .to_string()
    }
}

pub struct LoopbackBroadcastServer {
    local_addr: std::net::SocketAddr,
    stop: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackBroadcastServer {
    /// Binds a strictly loopback-only (`127.0.0.1` / `::1`) read-only TCP broadcast server over a
    /// shared `MaelstromDataServer`. Fails closed on any non-loopback bind address (`PROP-SEC-01`).
    pub fn bind(
        shared_server: Arc<Mutex<MaelstromDataServer>>,
        bind_addr: &str,
    ) -> std::io::Result<Self> {
        let addr = parse_strict_loopback_addr(bind_addr)?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let reply = match read_bounded_loopback_line(&mut stream, || {}) {
                            Err(code) => loopback_refusal(code),
                            Ok(line) => {
                                let cmd = line.trim();
                                if let Ok(guard) = shared_server.lock() {
                                    if cmd.eq_ignore_ascii_case("manifest") {
                                        serde_json::to_string(
                                            &guard.latest_snapshot().available_data,
                                        )
                                        .unwrap_or_else(|_| "{}".to_string())
                                    } else if cmd.eq_ignore_ascii_case("domains") {
                                        guard.snapshot_domains_json(DataTopicMask::ALL.0)
                                    } else if let Some((prefix, rest)) = cmd.split_once(':') {
                                        if prefix.eq_ignore_ascii_case("domains") {
                                            // An unreadable mask must not widen to every domain.
                                            match rest.trim().parse::<u32>() {
                                                Ok(mask) => guard.snapshot_domains_json(mask),
                                                Err(_) => loopback_refusal("invalid-topic-mask"),
                                            }
                                        } else {
                                            guard.latest_json()
                                        }
                                    } else {
                                        guard.latest_json()
                                    }
                                } else {
                                    "{}".to_string()
                                }
                            }
                        };
                        let _ = writeln!(stream, "{}", reply);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            local_addr,
            stop,
            handle: Some(handle),
        })
    }

    /// Binds a strictly loopback-only (`127.0.0.1` / `::1`) read-only broadcast mirror fed by a
    /// `CategorizedDataSnapshot` topic subscription (`E-017b`). Uses caller-injected `spawn_worker`
    /// so library code never spawns ambient threads, seeds past initial boot defaults, and strips
    /// unobserved `ResourcesDomainState` default fields.
    pub fn bind_topic_stream(
        rx: Receiver<CategorizedDataSnapshot>,
        bind_addr: &str,
        spawn_worker: impl FnOnce(Box<dyn FnOnce() + Send>) -> thread::JoinHandle<()>,
    ) -> std::io::Result<Self> {
        let addr = parse_strict_loopback_addr(bind_addr)?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let mut mirror = BroadcastTopicMirror::default();
        if let Ok(initial) = rx.try_recv() {
            mirror.seed(&initial);
        }

        let handle = spawn_worker(Box::new(move || {
            while !stop_flag.load(std::sync::atomic::Ordering::Acquire) {
                for snap in rx.try_iter() {
                    mirror.apply(snap);
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        for snap in rx.try_iter() {
                            mirror.apply(snap);
                        }
                        let reply = match read_bounded_loopback_line(&mut stream, || {
                            for snap in rx.try_iter() {
                                mirror.apply(snap);
                            }
                        }) {
                            Err(err_code) => serde_json::json!({
                                "ok": false,
                                "error": err_code
                            })
                            .to_string(),
                            Ok(line) => {
                                let cmd = line.trim();
                                if cmd.is_empty() || cmd.eq_ignore_ascii_case("status") {
                                    mirror.render_status()
                                } else if cmd.eq_ignore_ascii_case("domains") {
                                    mirror.render_domains(DataTopicMask::ALL)
                                } else if let Some((prefix, rest)) = cmd.split_once(':') {
                                    if prefix.eq_ignore_ascii_case("domains") {
                                        match rest.trim().parse::<u32>() {
                                            Ok(bits) => {
                                                mirror.render_domains(DataTopicMask::from_u32(bits))
                                            }
                                            Err(_) => serde_json::json!({
                                                "ok": false,
                                                "error": "invalid-topic-mask"
                                            })
                                            .to_string(),
                                        }
                                    } else {
                                        serde_json::json!({
                                            "ok": false,
                                            "error": "unknown-command"
                                        })
                                        .to_string()
                                    }
                                } else {
                                    serde_json::json!({
                                        "ok": false,
                                        "error": "unknown-command"
                                    })
                                    .to_string()
                                }
                            }
                        };
                        let _ = writeln!(stream, "{reply}");
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        }));

        Ok(Self {
            local_addr,
            stop,
            handle: Some(handle),
        })
    }

    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.local_addr
    }
}

impl Drop for LoopbackBroadcastServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(all(test, feature = "w101-builtin"))]
mod tests {
    use super::*;

    #[test]
    fn test_data_server_validates_fresh_run_defragments_and_broadcasts() {
        let mut srv = MaelstromDataServer::new_w101_default("build-12fe6958");
        let rx = srv.subscribe();
        let initial = rx.try_recv().unwrap();
        assert_eq!(initial.sequence, 0);

        let sample = ClientMemorySample {
            process_id: 58724,
            image_hash: "build-12fe6958".into(),
            module_base: 0x7FF7_0000_0000,
            observed_blocks: vec![
                ("w101.ui_tree_root".into(), 0x7FF7_0010_0000, 0x18, true),
                ("w101.client_pose".into(), 0x7FF7_0020_0000, 0x24, true),
            ],
        };
        let report = srv.validate_fresh_run(100.0, &sample);
        assert!(report.build_hash_matched);
        assert_eq!(report.shifts_detected.len(), 2);
        assert_eq!(srv.latest_snapshot().run_id, 1);

        let broadcast = rx.try_recv().unwrap();
        assert_eq!(broadcast.sequence, 1);
        assert_eq!(broadcast.last_memory_report.unwrap().fresh_run_id, 1);
    }

    #[test]
    fn test_loopback_broadcast_server_serves_snapshot() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpStream;

        let srv = Arc::new(Mutex::new(MaelstromDataServer::new_w101_default("hash-ok")));
        let listener = LoopbackBroadcastServer::bind(Arc::clone(&srv), "127.0.0.1:0").unwrap();
        let addr = listener.local_addr();

        let mut stream = TcpStream::connect(addr).unwrap();
        writeln!(stream, "snapshot").unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        assert!(line.contains("\"build_hash\":\"hash-ok\""));

        // An unreadable mask, and a command whose line never ends, are refused rather than
        // answered with every domain or executed partially.
        let refusal = |sent: &str| {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream.write_all(sent.as_bytes()).unwrap();
            let mut line = String::new();
            BufReader::new(&mut stream).read_line(&mut line).unwrap();
            let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["ok"], false, "{reply}");
            reply["error"].as_str().unwrap().to_string()
        };
        assert_eq!(refusal("domains:not-a-number\n"), "invalid-topic-mask");
        assert_eq!(refusal("manifest"), "query-timeout");
    }
}

#[cfg(test)]
mod adapter_snapshot_tests {
    use super::*;

    #[test]
    fn a_caller_subscribes_by_capability_without_naming_the_module() {
        let mut srv = MaelstromDataServer::new("build");
        assert!(srv.subscribe_capability("w101.fishing.session").is_none());
        assert_eq!(
            srv.categorized.actions().registered_capabilities,
            ["data.registry"]
        );
        assert!(srv.subscribe_capability("data.registry").is_some());
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn the_w101_stack_loads_whole_with_every_call_provided() {
        let mut srv = MaelstromDataServer::new_w101_default("build");
        assert!(srv.categorized.modules().unresolved_calls().is_empty());
        assert_eq!(
            srv.categorized.modules().len(),
            maelstrom_w101::module_registries::STACK.len() + 1
        );
        let (found, _, receiver) = srv
            .subscribe_capability("w101.combat.turn-evaluate")
            .expect("registered by the W101 stack");
        assert!(found.module.ends_with("combat_turn_evaluator"));
        let first = receiver.recv().expect("initial snapshot");
        assert!(first.context.is_some() && first.resources.is_some());
        assert!(first.intent.is_none() && first.actions.is_none());
    }
    use maelstrom_core::data_service::{
        AdapterUiTreeNode, ObservationIdentity, ObservedContextBooleans,
    };

    #[test]
    fn adapter_snapshot_ingestion_receipt_and_subscriber_readback_share_observation_identity() {
        let mut srv = MaelstromDataServer::new("test-build-hash");
        let ctx_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Context));
        let res_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Resources));
        // Drain initial subscribe snapshots.
        let initial_ctx = ctx_rx.try_recv().expect("initial context snapshot");
        assert!(initial_ctx
            .build_subscriber_readback("w101-qual-sub")
            .is_err());
        let _ = res_rx.try_recv().expect("initial resources snapshot");

        let snapshot = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "w101-idle-obs-001".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "w101-internal-adapter".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(1_888_684_710),
                captured_ms: 1_764_730_123_456,
            },
            zone: Some("WizardCity/WC_Hub".to_string()),
            position: Some([12.5, -4.0, 0.0]),
            yaw_rad: Some(0.75),
            booleans: ObservedContextBooleans {
                in_combat: Some(false),
                grounded: Some(true),
                dialogue_open: None,
                ..ObservedContextBooleans::default()
            },
            active_ui_prompt: None,
            ui_node_count: 2,
            ui_tree_nodes: vec![
                AdapterUiTreeNode {
                    node_id: "root".to_string(),
                    class_name: Some("Wizard Graphical Client".to_string()),
                    label: Some("Wizard101".to_string()),
                    visible: Some(true),
                },
                AdapterUiTreeNode {
                    node_id: "root/hud/vitals".to_string(),
                    class_name: Some("Window".to_string()),
                    label: Some("Vitals".to_string()),
                    visible: Some(true),
                },
            ],
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };

        let receipt = srv
            .ingest_adapter_snapshot(snapshot.clone())
            .expect("valid snapshot should ingest");
        assert_eq!(receipt.identity, snapshot.identity);
        assert_eq!(receipt.context_revision, 1);
        assert_eq!(receipt.subscribers_notified, 1);
        assert_eq!(receipt.ui_node_count, 2);
        assert_eq!(receipt.observed_booleans.in_combat, Some(false));
        assert_eq!(receipt.observed_booleans.grounded, Some(true));
        assert_eq!(receipt.observed_booleans.dialogue_open, None);

        // Resources-only subscriber must not receive Context snapshots.
        assert!(res_rx.try_recv().is_err());

        // Context subscriber receives snapshot and emits matching readback receipt.
        let delivered = ctx_rx.try_recv().expect("context subscriber delivery");
        let readback = delivered
            .build_subscriber_readback("w101-qual-sub")
            .expect("subscriber readback receipt");
        assert!(readback.matches_ingestion(&receipt));
        assert_eq!(readback.identity, snapshot.identity);
        assert_eq!(readback.observed_booleans.dialogue_open, None);
    }

    #[test]
    fn absent_provider_preserves_unknown_booleans_through_ingestion_and_subscriber_readback() {
        let mut srv = MaelstromDataServer::new("test-build-hash");
        let ctx_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Context));
        let _ = ctx_rx.try_recv().expect("initial snapshot");

        // Seed an earlier present observation so we prove absent-provider clears stale state.
        let present = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "w101-present-001".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "w101-internal-adapter".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(1_888_684_710),
                captured_ms: 1_764_730_200_000,
            },
            zone: Some("WizardCity/WC_Hub".to_string()),
            position: Some([1.0, 2.0, 3.0]),
            yaw_rad: Some(0.5),
            booleans: ObservedContextBooleans {
                in_combat: Some(true),
                loading: Some(false),
                ..ObservedContextBooleans::default()
            },
            active_ui_prompt: Some("Talk".to_string()),
            ui_node_count: 1,
            ui_tree_nodes: vec![AdapterUiTreeNode {
                node_id: "root/dialog".to_string(),
                class_name: Some("Window".to_string()),
                label: Some("Talk".to_string()),
                visible: Some(true),
            }],
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        let _ = srv.ingest_adapter_snapshot(present).expect("present");
        let _ = ctx_rx.try_recv().expect("present delivery");

        let absent = AdapterInternalSnapshot::absent_provider(
            "w101-absent-002",
            "wizard101",
            "uia-raw-view",
            Some(59852),
            Some(1_888_684_710),
            1_764_730_200_500,
        );
        let receipt = srv
            .ingest_adapter_snapshot(absent.clone())
            .expect("absent provider snapshot should ingest");
        assert!(!receipt.identity.provider_present);
        assert!(receipt.observed_booleans.all_unknown());
        assert_eq!(receipt.ui_node_count, 0);
        assert_eq!(receipt.subscribers_notified, 1);

        let delivered = ctx_rx.try_recv().expect("absent delivery");
        let ctx = delivered.context.as_ref().expect("context payload");
        assert_eq!(ctx.zone, "Unknown");
        assert_eq!(ctx.position, None);
        assert!(ctx.observed_booleans.all_unknown());

        let readback = delivered
            .build_subscriber_readback("w101-qual-sub")
            .expect("absent readback");
        assert!(readback.matches_ingestion(&receipt));
        assert!(!readback.identity.provider_present);
        assert!(readback.observed_booleans.all_unknown());
    }

    #[test]
    fn invalid_adapter_snapshots_fail_closed_without_notifying_subscribers() {
        let mut srv = MaelstromDataServer::new("test-build-hash");
        let ctx_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Context));
        let _ = ctx_rx.try_recv().expect("initial snapshot");

        // 1. Absent provider fabricating in_combat = Some(false) must be rejected.
        let mut fabricated = AdapterInternalSnapshot::absent_provider(
            "w101-bad-001",
            "wizard101",
            "uia-raw-view",
            Some(59852),
            Some(1_888_684_710),
            1_764_730_300_000,
        );
        fabricated.booleans.in_combat = Some(false);
        assert!(srv.ingest_adapter_snapshot(fabricated).is_err());

        // 2. Un-timestamped snapshot (captured_ms == 0) must be rejected.
        let untimestamped = AdapterInternalSnapshot::absent_provider(
            "w101-bad-002",
            "wizard101",
            "uia-raw-view",
            Some(59852),
            Some(1_888_684_710),
            0,
        );
        assert!(srv.ingest_adapter_snapshot(untimestamped).is_err());

        // 3. Mismatched ui_node_count vs ui_tree_nodes must be rejected.
        let mismatched_nodes = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "w101-bad-003".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "w101-internal-adapter".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(1_888_684_710),
                captured_ms: 1_764_730_300_500,
            },
            ui_node_count: 5,
            ui_tree_nodes: vec![AdapterUiTreeNode {
                node_id: "only-one".to_string(),
                class_name: None,
                label: None,
                visible: None,
            }],
            ..AdapterInternalSnapshot::default()
        };
        assert!(srv.ingest_adapter_snapshot(mismatched_nodes).is_err());

        // Subscriber must not have received anything from rejected snapshots.
        assert!(ctx_rx.try_recv().is_err());
        assert_eq!(srv.categorized.sequence(), 0);
    }

    #[test]
    fn provider_patch_preserves_sibling_context_and_observed_vitals_clear_to_unknown() {
        let mut srv = MaelstromDataServer::new("test-build-hash");
        let ctx_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Context));
        let res_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Resources));
        let _ = ctx_rx.try_recv().expect("initial ctx");
        let _ = res_rx.try_recv().expect("initial res");

        let pose = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "pose-1".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "w101-memory".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(10),
                captured_ms: 5_000,
            },
            zone: Some("WizardCity/WC_Hub".to_string()),
            position: Some([4.0, 5.0, 0.0]),
            yaw_rad: Some(0.5),
            booleans: ObservedContextBooleans {
                in_combat: Some(false),
                ..ObservedContextBooleans::default()
            },
            active_ui_prompt: None,
            ui_node_count: 0,
            ui_tree_nodes: Vec::new(),
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        srv.ingest_provider_patch(pose).expect("pose");
        let _ = ctx_rx.try_recv().expect("pose delivered");

        // Sibling sensor patch arrives within 2s window with only prompt -> pose/zone preserved!
        let prompt = AdapterInternalSnapshot {
            identity: ObservationIdentity {
                observation_id: "prompt-2".to_string(),
                game_id: "wizard101".to_string(),
                provider_id: "rust-host-sensors:wgc-cached".to_string(),
                provider_present: true,
                target_pid: Some(59852),
                target_hwnd: Some(10),
                captured_ms: 5_200,
            },
            zone: None,
            position: None,
            yaw_rad: None,
            booleans: ObservedContextBooleans::default(),
            active_ui_prompt: Some("Press X".to_string()),
            ui_node_count: 0,
            ui_tree_nodes: Vec::new(),
            tracked_quest: None,
            inventory: None,
            observed_vitals: None,
        };
        srv.ingest_provider_patch(prompt).expect("prompt");
        let merged = ctx_rx.try_recv().expect("merged ctx").context.expect("ctx");
        assert_eq!(merged.zone, "WizardCity/WC_Hub");
        assert_eq!(merged.observed_yaw_rad, Some(0.5));
        assert_eq!(merged.active_ui_prompt.as_deref(), Some("Press X"));

        // Publish vitals then clear them when HUD disappears.
        srv.publish_observed_vitals(Some(0.9), Some(0.8), None);
        let r1 = res_rx.try_recv().expect("vitals 1").resources.expect("res");
        assert_eq!(r1.observed_vitals.health_ratio, Some(0.9));
        assert_eq!(r1.observed_vitals.mana_ratio, Some(0.8));
        assert_eq!(r1.observed_vitals.energy_ratio, None);

        srv.publish_observed_vitals(None, None, None);
        let r2 = res_rx
            .try_recv()
            .expect("vitals cleared")
            .resources
            .expect("res");
        assert!(r2.observed_vitals.all_unknown());
    }

    #[test]
    fn publish_observed_vitals_broadcasts_immediately_to_legacy_mirror_and_carries_identity() {
        let mut srv = MaelstromDataServer::new("test-build-hash");
        let legacy_rx = srv.subscribe();
        let res_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Resources));
        let _ = legacy_rx.try_recv().expect("initial legacy");
        let _ = res_rx.try_recv().expect("initial resources");

        let id = ObservationIdentity {
            observation_id: "w101-vitals-42".to_string(),
            game_id: "wizard101".to_string(),
            provider_id: "rust-host-sensors:wgc-cached".to_string(),
            provider_present: true,
            target_pid: Some(59852),
            target_hwnd: Some(1_888_684_710),
            captured_ms: 12_345,
        };
        srv.publish_observed_vitals_with_identity(Some(id.clone()), Some(0.88), Some(0.71), None);

        // Legacy BroadcastSnapshot subscriber receives vitals immediately without waiting for another broadcast.
        let legacy = legacy_rx
            .try_recv()
            .expect("legacy mirror broadcast on vitals update");
        assert_eq!(legacy.health_ratio, Some(0.88));
        assert_eq!(legacy.mana_ratio, Some(0.71));
        assert_eq!(legacy.timestamp_ms, 12_345.0);

        let res = res_rx
            .try_recv()
            .expect("resources subscriber")
            .resources
            .expect("resources payload");
        assert_eq!(res.observation_identity.as_ref(), Some(&id));
        assert_eq!(res.observed_vitals.health_ratio, Some(0.88));
    }

    #[test]
    fn loading_tableless_workspace_for_different_game_clears_prior_knowledge() {
        let mut srv = MaelstromDataServer::new("test-build-hash");
        let know_rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Knowledge));
        let _ = know_rx.try_recv().expect("initial knowledge");

        // Seed wizard101 knowledge first.
        srv.categorized.publish_knowledge(KnowledgeDomainState {
            game_id: "wizard101".to_string(),
            pack_version: 1,
            world_topology_json: Some("{\"anchors\":[{\"id\":\"hub\"}]}".to_string()),
            combat_knowledge_json: Some("{\"spells\":[]}".to_string()),
            anchor_count: 1,
            ..Default::default()
        });
        assert!(srv.categorized.knowledge().world_topology_json.is_some());

        // Create a real directory with zero knowledge JSON tables for another game (`dodge`).
        let tmp_dir =
            std::env::temp_dir().join(format!("maelstrom_tableless_ws_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let (has_topo, has_combat, anchors) = srv
            .load_workspace_knowledge_dir("dodge", &tmp_dir)
            .expect("load tableless workspace");
        let _ = std::fs::remove_dir_all(&tmp_dir);

        assert!(!has_topo);
        assert!(!has_combat);
        assert_eq!(anchors, 0);
        assert_eq!(srv.categorized.knowledge().game_id, "dodge");
        assert!(srv.categorized.knowledge().world_topology_json.is_none());
        assert!(srv.categorized.knowledge().combat_knowledge_json.is_none());
        assert_eq!(srv.categorized.knowledge().anchor_count, 0);

        let delivered = know_rx
            .try_recv()
            .expect("knowledge subscriber notified on clear")
            .knowledge
            .expect("knowledge payload");
        assert_eq!(delivered.game_id, "dodge");
        assert!(delivered.world_topology_json.is_none());
    }

    #[test]
    fn a_context_without_identity_withdraws_the_broadcast_observation() {
        let context =
            |revision: u64, identity: Option<ObservationIdentity>| CategorizedDataSnapshot {
                context: Some(maelstrom_core::data_service::ContextDomainState {
                    revision,
                    observation_identity: identity,
                    ..Default::default()
                }),
                ..Default::default()
            };
        let live = ObservationIdentity {
            observation_id: "obs-1".into(),
            game_id: "w101".into(),
            provider_id: "hud".into(),
            provider_present: true,
            target_pid: Some(10),
            target_hwnd: Some(20),
            captured_ms: 5_000,
        };
        let mut mirror = BroadcastTopicMirror::default();
        mirror.apply(context(1, Some(live)));
        assert!(mirror.render_domains(DataTopicMask::ALL).contains("obs-1"));
        mirror.apply(context(2, None));
        assert!(!mirror.render_domains(DataTopicMask::ALL).contains("obs-1"));
    }

    #[test]
    fn loopback_topic_stream_enforces_loopback_omits_boot_defaults_and_sanitizes_resources() {
        let mut srv = MaelstromDataServer::new("build-loopback");
        let rx = srv.subscribe_topics(DataTopicMask::ALL);

        // Non-loopback bind address must fail closed (PROP-SEC-01).
        let rejected = LoopbackBroadcastServer::bind_topic_stream(
            srv.subscribe_topics(DataTopicMask::ALL),
            "0.0.0.0:0",
            std::thread::spawn,
        );
        assert!(matches!(
            rejected,
            Err(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied
        ));

        let server =
            LoopbackBroadcastServer::bind_topic_stream(rx, "127.0.0.1:0", std::thread::spawn)
                .expect("bind loopback");
        let addr = server.local_addr();
        assert!(addr.ip().is_loopback());

        let query = |cmd: &str| -> serde_json::Value {
            let mut stream = std::net::TcpStream::connect(addr).expect("connect loopback");
            writeln!(stream, "{cmd}").expect("write cmd");
            let mut line = String::new();
            BufReader::new(stream)
                .read_line(&mut line)
                .expect("read reply");
            serde_json::from_str(&line).expect("parse reply json")
        };

        // 1. Before any live update, boot defaults are withheld.
        let before = query("domains");
        assert_eq!(before["ok"], true);
        assert_eq!(before["read_only"], true);
        assert!(before.get("resources").is_none(), "{before}");
        assert!(before.get("context").is_none(), "{before}");
        assert_eq!(query("status")["observed_topics"], serde_json::json!([]));

        // 2. Live vitals publish appears under `resources` with legacy defaults stripped.
        srv.publish_observed_vitals_with_identity(
            Some(ObservationIdentity {
                observation_id: "obs-lb-1".into(),
                game_id: "w101".into(),
                provider_id: "hud".into(),
                provider_present: true,
                target_pid: Some(10),
                target_hwnd: Some(20),
                captured_ms: 5_000,
            }),
            Some(0.65),
            Some(0.40),
            None,
        );
        let res_only = query(&format!("domains:{}", DataTopic::Resources as u32));
        assert_eq!(res_only["ok"], true, "{res_only}");
        assert_eq!(
            res_only["resources"]["observed_vitals"]["health_ratio"],
            0.65
        );
        assert_eq!(res_only["resources"]["observed_vitals"]["mana_ratio"], 0.40);
        assert!(
            res_only["resources"].get("health_ratio").is_none(),
            "legacy health_ratio must be stripped: {res_only}"
        );
        assert!(
            res_only["resources"].get("wizard_school").is_none(),
            "default wizard_school must be stripped: {res_only}"
        );

        // 3. Invalid mask and unknown command fail closed.
        assert_eq!(query("domains:not-a-number")["ok"], false);
        assert_eq!(query("mutate")["ok"], false);

        // 4. A stalled slow client times out within the tight 50 ms budget (`query-timeout`)
        //    without stalling subsequent normal loopback queries (`P-22`).
        let mut slow_client = std::net::TcpStream::connect(addr).expect("connect slow client");
        slow_client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("read timeout");
        let t0 = std::time::Instant::now();
        let mut slow_reply = String::new();
        BufReader::new(&mut slow_client)
            .read_line(&mut slow_reply)
            .expect("read slow timeout reply");
        let elapsed = t0.elapsed();
        let slow_json: serde_json::Value =
            serde_json::from_str(&slow_reply).expect("parse slow timeout json");
        assert_eq!(slow_json["ok"], false, "{slow_json}");
        assert_eq!(slow_json["error"], "query-timeout", "{slow_json}");
        assert!(
            elapsed < Duration::from_millis(350),
            "slow client stalled worker for {elapsed:?} (expected <= ~50 ms budget)"
        );
        drop(slow_client);
        assert_eq!(query("status")["ok"], true);
    }
}
