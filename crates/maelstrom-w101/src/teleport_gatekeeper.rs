//! `teleport_gatekeeper`: Autonomous fast-travel and spatial recall supervisor.
//!
//! Manages fast-travel mechanics in Wizard101:
//! 1. Mark Location: Saves the character's current zone and coordinates (e.g. at a quest giver NPC)
//!    consuming mana (default: 10% minimum).
//! 2. Recall to Mark: Fast-travels directly back to the saved mark, bypassing multiple
//!    zone gate hops.
//! 3. Recall to Commons ("Go to Commons"): Instantly teleports the character from outer streets/dungeons
//!    back to The Commons hub, saving 2-4 walking zone transitions.
//! 4. Recall to Dorm ("Go Home"): Teleports to character dorm in Ravenwood.
//! 5. Cooldown & safety gating: Enforces teleport cooldown timer, combat safety, and mana validation.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.travel.teleport-gate",
        inputs: &["zone", "topology", "clock"],
        outputs: &["teleport-decision"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Knowledge,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

use crate::quest_domain::{resolve_canonical_zone, ZONE_COMMONS, ZONE_RAVENWOOD};

/// Configuration settings for automated fast travel and location recall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeleportConfig {
    /// Virtual key code emitted to mark location (default: 0x4D = 'M' key).
    pub mark_key_code: u32,
    /// Virtual key code emitted to recall to mark (default: 0x52 = 'R' key).
    pub recall_key_code: u32,
    /// Virtual key code emitted for "Go to Commons" (default: 0x43 = 'C' or compass action).
    pub commons_key_code: u32,
    /// Virtual key code emitted for "Go Home / Dorm" (default: 0x44 = 'D' key).
    pub dorm_key_code: u32,
    /// Minimum mana ratio required to place a location mark (default: 0.10).
    pub min_mark_mana_ratio: f64,
    /// Minimum cooldown in milliseconds between successive teleport executions (default: 30000.0).
    pub teleport_cooldown_ms: f64,
    /// Whether "Go to Commons" fast travel is enabled (default: true).
    pub allow_commons_recall: bool,
    /// Whether Mark / Recall fast travel is enabled (default: true).
    pub allow_mark_recall: bool,
    /// Whether "Go Home / Dorm" fast travel is enabled (default: false).
    pub allow_dorm_recall: bool,
    /// Minimum topological zone hop savings required to justify fast travel (default: 2).
    pub min_hop_savings_for_teleport: usize,
}

impl Default for TeleportConfig {
    fn default() -> Self {
        Self {
            mark_key_code: 0x4D,    // 'M'
            recall_key_code: 0x52,  // 'R'
            commons_key_code: 0x43, // 'C'
            dorm_key_code: 0x44,    // 'D'
            min_mark_mana_ratio: 0.10,
            teleport_cooldown_ms: 30000.0,
            allow_commons_recall: true,
            allow_mark_recall: true,
            allow_dorm_recall: false,
            min_hop_savings_for_teleport: 2,
        }
    }
}

/// Category of fast travel transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeleportType {
    /// Fast-travel to character's saved mark.
    RecallToMark,
    /// Fast-travel directly to The Commons central fountain.
    RecallToCommons,
    /// Fast-travel to character Dorm room in Ravenwood.
    RecallToDorm,
}

/// Saved spatial marker recorded in the game world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkedLocation {
    pub zone: String,
    pub pose: Pose2D,
    pub anchor_name: Option<String>,
    pub timestamp_ms: f64,
}

/// Rejection reason when a mark or recall operation cannot be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeleportRejectionReason {
    InCombat,
    OnCooldown,
    InsufficientMana,
    FeatureDisabled,
    NoActiveMark,
    DestinationNotCloser,
    SameZoneNoSavings,
}

/// Action decision emitted when evaluating navigation shortcuts.
#[derive(Debug, Clone, PartialEq)]
pub enum TeleportDecision {
    /// No fast-travel shortcut recommended; proceed with standard walking path.
    None,
    /// Place a location mark at current position.
    MarkCurrent {
        reason: String,
        events: Vec<InputEvent>,
    },
    /// Execute fast-travel teleportation to destination zone.
    ExecuteTeleport {
        teleport_type: TeleportType,
        target_zone: String,
        target_pose: Option<Pose2D>,
        events: Vec<InputEvent>,
    },
}

/// Fast-travel supervisor coordinating location marking, recall cooldowns, and topological shortcuts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeleportGatekeeper {
    config: TeleportConfig,
    active_mark: Option<MarkedLocation>,
    last_teleport_ms: f64,
    last_mark_ms: f64,
    teleports_executed: u32,
    marks_set: u32,
}

impl Default for TeleportGatekeeper {
    fn default() -> Self {
        Self::new(TeleportConfig::default())
    }
}

impl TeleportGatekeeper {
    /// Creates a new `TeleportGatekeeper` with default configuration.
    pub fn new(config: TeleportConfig) -> Self {
        Self {
            config,
            active_mark: None,
            last_teleport_ms: -60000.0, // Initialized so teleport is immediately available
            last_mark_ms: 0.0,
            teleports_executed: 0,
            marks_set: 0,
        }
    }

    #[inline]
    pub fn config(&self) -> &TeleportConfig {
        &self.config
    }

    #[inline]
    pub fn active_mark(&self) -> Option<&MarkedLocation> {
        self.active_mark.as_ref()
    }

    #[inline]
    pub fn last_teleport_ms(&self) -> f64 {
        self.last_teleport_ms
    }

    #[inline]
    pub fn teleports_executed(&self) -> u32 {
        self.teleports_executed
    }

    #[inline]
    pub fn marks_set(&self) -> u32 {
        self.marks_set
    }

    #[inline]
    pub fn clear_mark(&mut self) {
        self.active_mark = None;
    }

    #[inline]
    pub fn set_mark(&mut self, mark: MarkedLocation) {
        self.active_mark = Some(mark);
        self.marks_set += 1;
    }

    /// Computes the remaining cooldown in milliseconds until the next teleport can be dispatched.
    #[inline]
    pub fn remaining_cooldown_ms(&self, now_ms: f64) -> f64 {
        (self.config.teleport_cooldown_ms - (now_ms - self.last_teleport_ms)).max(0.0)
    }

    /// Returns `true` if teleport cooldown has fully expired.
    #[inline]
    pub fn is_teleport_ready(&self, now_ms: f64) -> bool {
        now_ms - self.last_teleport_ms >= self.config.teleport_cooldown_ms
    }

    /// Places a location mark at the current zone and pose, emitting input events.
    pub fn mark_location(
        &mut self,
        now_ms: f64,
        zone: &str,
        pose: Pose2D,
        anchor_name: Option<String>,
        mana_ratio: Option<f64>,
    ) -> Result<Vec<InputEvent>, TeleportRejectionReason> {
        if !self.config.allow_mark_recall {
            return Err(TeleportRejectionReason::FeatureDisabled);
        }

        // Unread mana (`None`) fails closed so mark_location never spends unknown mana.
        let mana_safe = mana_ratio.is_some_and(|m| m >= self.config.min_mark_mana_ratio);
        if !mana_safe {
            return Err(TeleportRejectionReason::InsufficientMana);
        }

        let canonical_zone = resolve_canonical_zone(zone)
            .unwrap_or_else(|| zone.trim())
            .to_string();
        self.active_mark = Some(MarkedLocation {
            zone: canonical_zone,
            pose,
            anchor_name,
            timestamp_ms: now_ms,
        });
        self.last_mark_ms = now_ms;
        self.marks_set += 1;

        // Emit Mark Location key combination
        let events = vec![
            InputEvent::KeyDown {
                key_code: self.config.mark_key_code,
            },
            InputEvent::Sleep { duration_ms: 100 },
            InputEvent::KeyUp {
                key_code: self.config.mark_key_code,
            },
        ];

        Ok(events)
    }
}

/// Computes exact minimum gate hops from `zone` to The Commons directly from `topology`
/// (`WorldTopologyPack` / `games/w101/world_topology.json`, P-16). Returns `None` for any
/// unrecognised zone or any zone with no sourced link path to `COMMONS`, so unsourced zones
/// never justify `RecallToCommons` (E-012).
pub fn hops_to_commons_in(
    topology: &crate::world_topology_pack::WorldTopologyPack,
    zone: &str,
) -> Option<usize> {
    let canonical = resolve_canonical_zone(zone).unwrap_or_else(|| zone.trim());
    topology
        .hop_distance_between(canonical, "COMMONS")
        .or_else(|| topology.hop_distance_between(zone, "COMMONS"))
}

impl TeleportGatekeeper {
    /// Evaluates whether fast-travel provides substantial topological shortcut savings over walking,
    /// using the default `WorldTopologyPack::w101_default()` topology graph.
    pub fn evaluate_fast_travel(
        &self,
        now_ms: f64,
        current_zone: &str,
        destination_zone: &str,
        planned_hops_count: usize,
        in_combat: bool,
    ) -> TeleportDecision {
        let topology = crate::world_topology_pack::WorldTopologyPack::w101_default();
        self.evaluate_fast_travel_with_topology(
            now_ms,
            current_zone,
            destination_zone,
            planned_hops_count,
            in_combat,
            &topology,
        )
    }

    /// Evaluates whether fast-travel provides substantial topological shortcut savings over walking,
    /// deriving gate-hop counts directly from the supplied `topology` pack (`world_topology.json`).
    pub fn evaluate_fast_travel_with_topology(
        &self,
        now_ms: f64,
        current_zone: &str,
        destination_zone: &str,
        planned_hops_count: usize,
        in_combat: bool,
        topology: &crate::world_topology_pack::WorldTopologyPack,
    ) -> TeleportDecision {
        if in_combat || !self.is_teleport_ready(now_ms) {
            return TeleportDecision::None;
        }

        let start = resolve_canonical_zone(current_zone).unwrap_or_else(|| current_zone.trim());
        let dest =
            resolve_canonical_zone(destination_zone).unwrap_or_else(|| destination_zone.trim());

        if start.eq_ignore_ascii_case(dest) {
            return TeleportDecision::None;
        }

        // 1. Evaluate Recall to Mark
        if self.config.allow_mark_recall {
            if let Some(ref mark) = self.active_mark {
                if mark.zone.eq_ignore_ascii_case(dest) && planned_hops_count >= 1 {
                    let events = vec![
                        InputEvent::KeyDown {
                            key_code: self.config.recall_key_code,
                        },
                        InputEvent::Sleep { duration_ms: 100 },
                        InputEvent::KeyUp {
                            key_code: self.config.recall_key_code,
                        },
                    ];
                    return TeleportDecision::ExecuteTeleport {
                        teleport_type: TeleportType::RecallToMark,
                        target_zone: mark.zone.clone(),
                        target_pose: Some(mark.pose),
                        events,
                    };
                }
            }
        }

        // 2. Evaluate Recall to Commons ("Go to Commons")
        if self.config.allow_commons_recall && !start.eq_ignore_ascii_case(ZONE_COMMONS) {
            // Savings are the planned walk minus the walk that remains after landing in the
            // Commons; a destination with no sourced route from there never justifies the recall.
            // A starting zone with no sourced route is not trusted either (E-012).
            if let (Some(_), Some(remaining_hops)) = (
                hops_to_commons_in(topology, start),
                hops_to_commons_in(topology, dest),
            ) {
                if planned_hops_count.saturating_sub(remaining_hops)
                    >= self.config.min_hop_savings_for_teleport
                {
                    let events = vec![
                        InputEvent::KeyDown {
                            key_code: self.config.commons_key_code,
                        },
                        InputEvent::Sleep { duration_ms: 100 },
                        InputEvent::KeyUp {
                            key_code: self.config.commons_key_code,
                        },
                    ];
                    return TeleportDecision::ExecuteTeleport {
                        teleport_type: TeleportType::RecallToCommons,
                        target_zone: ZONE_COMMONS.to_string(),
                        target_pose: Some(Pose2D::new(0.0, 0.0, 0.0)),
                        events,
                    };
                }
            }
        }

        // 3. Evaluate Recall to Dorm ("Go Home")
        if self.config.allow_dorm_recall
            && dest.eq_ignore_ascii_case(ZONE_RAVENWOOD)
            && !start.eq_ignore_ascii_case(ZONE_RAVENWOOD)
            && planned_hops_count >= self.config.min_hop_savings_for_teleport
        {
            let events = vec![
                InputEvent::KeyDown {
                    key_code: self.config.dorm_key_code,
                },
                InputEvent::Sleep { duration_ms: 100 },
                InputEvent::KeyUp {
                    key_code: self.config.dorm_key_code,
                },
            ];
            return TeleportDecision::ExecuteTeleport {
                teleport_type: TeleportType::RecallToDorm,
                target_zone: ZONE_RAVENWOOD.to_string(),
                target_pose: Some(Pose2D::new(0.0, 0.0, 0.0)),
                events,
            };
        }

        TeleportDecision::None
    }

    /// Records that a fast-travel teleportation was physically dispatched.
    pub fn record_teleport_dispatched(&mut self, now_ms: f64, teleport_type: TeleportType) {
        self.last_teleport_ms = now_ms;
        self.teleports_executed += 1;

        // In Wizard101, recalling to a mark consumes the mark
        if teleport_type == TeleportType::RecallToMark {
            self.active_mark = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_teleport_gatekeeper_initial_state() {
        let gatekeeper = TeleportGatekeeper::default();
        assert!(gatekeeper.is_teleport_ready(0.0));
        assert_eq!(gatekeeper.remaining_cooldown_ms(0.0), 0.0);
        assert_eq!(gatekeeper.active_mark(), None);
        assert_eq!(gatekeeper.teleports_executed(), 0);
        assert_eq!(gatekeeper.marks_set(), 0);
    }

    #[test]
    fn test_mark_location_lifecycle_and_mana_gate() {
        let mut gatekeeper = TeleportGatekeeper::default();
        let pose = Pose2D::new(10.0, 20.0, 90.0);

        // Low mana blocks marking
        let res_low = gatekeeper.mark_location(
            100.0,
            "WizardCity_HeadmastersOffice",
            pose,
            Some("Merle Ambrose".to_string()),
            Some(0.05),
        );
        assert_eq!(res_low, Err(TeleportRejectionReason::InsufficientMana));

        // Sufficient mana succeeds
        let res_ok = gatekeeper.mark_location(
            200.0,
            "WizardCity_HeadmastersOffice",
            pose,
            Some("Merle Ambrose".to_string()),
            Some(0.50),
        );
        assert!(res_ok.is_ok());
        let events = res_ok.unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(gatekeeper.marks_set(), 1);

        let mark = gatekeeper.active_mark().expect("Active mark should be set");
        assert_eq!(mark.zone, crate::quest_domain::ZONE_HEADMASTER_OFFICE);
        assert_eq!(mark.anchor_name, Some("Merle Ambrose".to_string()));
    }

    #[test]
    fn test_evaluate_fast_travel_recall_to_mark() {
        let mut gatekeeper = TeleportGatekeeper::default();
        let pose = Pose2D::new(0.0, 50.0, 0.0);

        // Mark Headmaster's Office at Merle Ambrose
        let _ = gatekeeper
            .mark_location(
                0.0,
                "WizardCity_HeadmastersOffice",
                pose,
                Some("Merle Ambrose".to_string()),
                Some(1.0),
            )
            .unwrap();

        // While in Triton Avenue (3 hops away from Office), evaluate fast travel to Office
        let decision = gatekeeper.evaluate_fast_travel(
            1000.0,
            "WizardCity_TritonAvenue",
            "WizardCity_HeadmastersOffice",
            3,
            false,
        );

        match decision {
            TeleportDecision::ExecuteTeleport {
                teleport_type,
                target_zone,
                ..
            } => {
                assert_eq!(teleport_type, TeleportType::RecallToMark);
                assert_eq!(target_zone, crate::quest_domain::ZONE_HEADMASTER_OFFICE);
            }
            _ => panic!("Expected ExecuteTeleport(RecallToMark), got {:?}", decision),
        }

        // Record dispatch -> consumes mark and triggers 30s cooldown
        gatekeeper.record_teleport_dispatched(1000.0, TeleportType::RecallToMark);
        assert_eq!(gatekeeper.teleports_executed(), 1);
        assert_eq!(gatekeeper.active_mark(), None);
        assert!(!gatekeeper.is_teleport_ready(15000.0));
        assert!(gatekeeper.is_teleport_ready(31001.0));
    }

    #[test]
    fn test_evaluate_fast_travel_recall_to_commons() {
        let gatekeeper = TeleportGatekeeper::default();

        // While in Triton Avenue, heading to The Commons (2 hops away, saves 2 hops)
        let decision = gatekeeper.evaluate_fast_travel(
            0.0,
            "WizardCity_TritonAvenue",
            "WizardCity_Commons",
            2,
            false,
        );

        match decision {
            TeleportDecision::ExecuteTeleport {
                teleport_type,
                target_zone,
                ..
            } => {
                assert_eq!(teleport_type, TeleportType::RecallToCommons);
                assert_eq!(target_zone, ZONE_COMMONS);
            }
            _ => panic!(
                "Expected ExecuteTeleport(RecallToCommons), got {:?}",
                decision
            ),
        }

        // In combat, teleport is strictly suppressed
        let combat_decision = gatekeeper.evaluate_fast_travel(
            0.0,
            "WizardCity_TritonAvenue",
            "WizardCity_Commons",
            2,
            true,
        );
        assert_eq!(combat_decision, TeleportDecision::None);

        // Unrecognised zone must NOT fabricate 2-hop savings or trigger RecallToCommons (E-012).
        let unknown_decision = gatekeeper.evaluate_fast_travel(
            0.0,
            "InventedZoneThatDoesNotExist",
            "WizardCity_Commons",
            2,
            false,
        );
        assert_eq!(unknown_decision, TeleportDecision::None);

        // Pet Pavilion is 1 hop from The Commons (does not trigger 2-hop RecallToCommons).
        let pet_pavilion_decision =
            gatekeeper.evaluate_fast_travel(0.0, "PetPavilion", "WizardCity_Commons", 1, false);
        assert_eq!(pet_pavilion_decision, TeleportDecision::None);

        // Zones with no sourced route to The Commons justify no recall.
        for zone in ["Haunted Cave", "Dark Cave", "Dorm"] {
            let decision =
                gatekeeper.evaluate_fast_travel(0.0, zone, "WizardCity_Commons", 3, false);
            assert_eq!(decision, TeleportDecision::None, "{zone}");
        }
        assert!(matches!(
            gatekeeper.evaluate_fast_travel(0.0, "Triton Avenue", "WizardCity_Commons", 2, false),
            TeleportDecision::ExecuteTeleport { .. }
        ));

        // Unread mana fails closed on mark_location.
        let mut unread_gk = TeleportGatekeeper::default();
        assert_eq!(
            unread_gk.mark_location(10.0, "PetPavilion", Pose2D::new(0.0, 0.0, 0.0), None, None),
            Err(TeleportRejectionReason::InsufficientMana)
        );
    }

    #[test]
    fn test_hops_to_commons_matches_world_topology_json() {
        let raw = include_str!("../../../games/w101/world_topology.json");
        let pack: crate::world_topology_pack::WorldTopologyPack =
            serde_json::from_str(raw).expect("parse games/w101/world_topology.json");

        assert_eq!(hops_to_commons_in(&pack, "The Commons"), Some(0));
        assert_eq!(hops_to_commons_in(&pack, "PetPavilion"), Some(1));
        assert_eq!(hops_to_commons_in(&pack, "Nightside"), Some(1));
        assert_eq!(hops_to_commons_in(&pack, "Olde Town"), Some(2));
        assert_eq!(hops_to_commons_in(&pack, "Colossus Boulevard"), Some(2));
        assert_eq!(hops_to_commons_in(&pack, "Sunken City"), Some(2));
        assert_eq!(hops_to_commons_in(&pack, "Triton Avenue"), Some(3));
        assert_eq!(hops_to_commons_in(&pack, "Bazaar"), Some(3));
        assert_eq!(hops_to_commons_in(&pack, "Crab Alley"), Some(4));
        assert_eq!(hops_to_commons_in(&pack, "Krokotopia"), Some(3));

        // Zones absent from world_topology.json return None.
        assert_eq!(hops_to_commons_in(&pack, "Haunted Cave"), None);
        assert_eq!(hops_to_commons_in(&pack, "Dark Cave"), None);
        assert_eq!(hops_to_commons_in(&pack, "Dorm"), None);
        assert_eq!(hops_to_commons_in(&pack, "InventedZone"), None);
        assert_eq!(hops_to_commons_in(&pack, ""), None);
    }

    #[test]
    fn recall_to_commons_counts_the_walk_left_after_landing() {
        let gatekeeper = TeleportGatekeeper::default();
        // One gate from the destination: recalling to the Commons would only move away.
        assert_eq!(
            gatekeeper.evaluate_fast_travel(0.0, "Crab Alley", "Triton Avenue", 1, false),
            TeleportDecision::None
        );
        // A destination with no sourced route from the Commons cannot show a saving.
        assert_eq!(
            gatekeeper.evaluate_fast_travel(0.0, "Crab Alley", "InventedZone", 6, false),
            TeleportDecision::None
        );
    }

    #[test]
    fn runtime_topology_gives_the_same_commons_distances_as_the_json_pack() {
        let raw = include_str!("../../../games/w101/world_topology.json");
        let json: crate::world_topology_pack::WorldTopologyPack =
            serde_json::from_str(raw).expect("parse games/w101/world_topology.json");
        let built_in = crate::world_topology_pack::WorldTopologyPack::w101_default();
        assert_eq!(json.zones.len(), built_in.zones.len());
        for zone in &json.zones {
            assert_eq!(
                hops_to_commons_in(&built_in, &zone.zone_id),
                hops_to_commons_in(&json, &zone.zone_id),
                "{}",
                zone.zone_id
            );
        }
    }
}
