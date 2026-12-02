//! `data_server`: Maelstrom's unified backend state, memory validation/defragmentation,
//! and live broadcast server.
//!
//! Pulls deduced + client-supplied data, validates fresh-run memory against client memory,
//! tracks shifts & defragments memory availability, and broadcasts mapped state snapshots
//! to in-process subscribers and optional local loopback consumers.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use maelstrom_core::data_service::{
    ActionsDomainState, CategorizedDataSnapshot, CategorizedDataStore, ContextDomainState,
    DataTopic, DataTopicMask, GovernanceDomainState, IntentDomainState, KnowledgeDomainState,
    ResourcesDomainState,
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
    topic_subscribers: Vec<(DataTopicMask, Sender<CategorizedDataSnapshot>)>,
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
        Self {
            memory_registry: registry,
            router: MapRouter::new(),
            categorized: CategorizedDataStore::new(),
            latest: BroadcastSnapshot::empty(0, manifest),
            subscribers: Vec::new(),
            topic_subscribers: Vec::new(),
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
        if loaded.0
            || loaded.1
            || quest_anchors_json.is_some()
            || activity_catalog_json.is_some()
            || fishing_catalog_json.is_some()
            || pet_and_chest_catalog_json.is_some()
            || gardening_and_bazaar_catalog_json.is_some()
        {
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
        let clamped = DataTopicMask::from_u32(mask.0);
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(self.categorized.snapshot_filtered(clamped));
        self.topic_subscribers.push((clamped, tx));
        rx
    }

    pub fn publish_domain_json(&mut self, topic_bit: u32, json: &str) -> Result<u64, String> {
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

        self.notify_topic_subscribers(DataTopicMask::from_u32(topic_bit));
        Ok(rev)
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
        if let Some(loading) = self
            .latest
            .derived_facts
            .get("is_loading")
            .and_then(|s| s.parse::<bool>().ok())
        {
            ctx.loading = loading;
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
        self.notify_topic_subscribers(tick_mask);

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

    fn notify_topic_subscribers(&mut self, changed_mask: DataTopicMask) {
        let store = &self.categorized;
        self.topic_subscribers.retain(|(sub_mask, tx)| {
            if sub_mask.intersects(changed_mask) {
                tx.send(store.snapshot_filtered(*sub_mask)).is_ok()
            } else {
                true
            }
        });
    }
}

/// Optional loopback JSON-line server (`127.0.0.1:<port>`) allowing external hosts
/// (such as C# `ProjectMaelstrom` or local inspectors) to pull mapped snapshots cleanly.
pub struct LoopbackBroadcastServer {
    local_addr: std::net::SocketAddr,
    stop: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackBroadcastServer {
    pub fn bind(
        shared_server: Arc<Mutex<MaelstromDataServer>>,
        bind_addr: &str,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(bind_addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let Ok(cloned) = stream.try_clone() else {
                            continue;
                        };
                        let mut reader = BufReader::new(cloned);
                        let mut line = String::new();
                        let _ = reader.read_line(&mut line);
                        let cmd = line.trim();
                        let reply = if let Ok(guard) = shared_server.lock() {
                            if cmd.eq_ignore_ascii_case("manifest") {
                                serde_json::to_string(&guard.latest_snapshot().available_data)
                                    .unwrap_or_else(|_| "{}".to_string())
                            } else if cmd.eq_ignore_ascii_case("domains") {
                                guard.snapshot_domains_json(DataTopicMask::ALL.0)
                            } else if let Some((prefix, rest)) = cmd.split_once(':') {
                                if prefix.eq_ignore_ascii_case("domains") {
                                    let mask =
                                        rest.trim().parse::<u32>().unwrap_or(DataTopicMask::ALL.0);
                                    guard.snapshot_domains_json(mask)
                                } else {
                                    guard.latest_json()
                                }
                            } else {
                                guard.latest_json()
                            }
                        } else {
                            "{}".to_string()
                        };
                        let _ = writeln!(stream, "{}", reply);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(15));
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

    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.local_addr
    }
}

impl Drop for LoopbackBroadcastServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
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
    }
}
