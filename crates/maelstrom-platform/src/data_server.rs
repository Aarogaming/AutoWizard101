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

use maelstrom_core::maelstrom_vm::{
    AvailableDataManifest, ClientMemorySample, MapRouter, MemoryBlockDescriptor,
    MemoryMapRegistry, MemoryValidationReport, RecoveryMonitor, RecoveryPhase, WrapperCyclePhase,
};
use maelstrom_reflex::CaptureServiceStats;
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
    latest: BroadcastSnapshot,
    subscribers: Vec<Sender<BroadcastSnapshot>>,
    sequence: u64,
}

impl Default for MaelstromDataServer {
    fn default() -> Self {
        Self::new_w101_default("")
    }
}

impl MaelstromDataServer {
    pub fn new(expected_build_hash: impl Into<String>) -> Self {
        let registry = MemoryMapRegistry::new(expected_build_hash);
        let manifest = registry.manifest();
        Self {
            memory_registry: registry,
            router: MapRouter::new(),
            latest: BroadcastSnapshot::empty(0, manifest),
            subscribers: Vec::new(),
            sequence: 0,
        }
    }

    /// Creates a Maelstrom server pre-seeded with Wizard101 canonical memory/deducible
    /// descriptors so every fresh run can immediately verify shifts and defragment dead slots.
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
        srv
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
                        let reply = if let Ok(guard) = shared_server.lock() {
                            if line.trim().eq_ignore_ascii_case("manifest") {
                                serde_json::to_string(&guard.latest_snapshot().available_data)
                                    .unwrap_or_else(|_| "{}".to_string())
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

#[cfg(test)]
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
