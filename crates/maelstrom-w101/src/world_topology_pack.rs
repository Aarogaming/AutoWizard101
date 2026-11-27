//! `world_topology_pack`: Softcoded, multi-world topological atlas and spatial anchor pack.
//!
//! Unifies Wizard101 inter-zone portals, World Gate / Spiral Door links, Arcanum/Aquila hubs,
//! NPC/sigil anchors, sidewalk vs. center-lane corridors, and empirical corridor evidence grades
//! into a JSON-serializable pack (`world_topology.json`) loadable via `OnboardingRegistry` and
//! `MaelstromDataHub`.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

fn default_version() -> u32 {
    1
}

fn default_cost() -> f64 {
    10.0
}

fn default_true() -> bool {
    true
}

/// Empirical reliability grade of a spatial anchor or zone-portal corridor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CorridorGrade {
    Candidate,
    Repeatable,
    Blocked,
}

impl Default for CorridorGrade {
    fn default() -> Self {
        Self::Candidate
    }
}

/// Physical mechanism used to cross between two connected zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZoneTransitionKind {
    WalkGate,
    WorldGateSpiralDoor,
    SigilInstance,
    TeleporterPad,
    TransportNpc,
}

impl Default for ZoneTransitionKind {
    fn default() -> Self {
        Self::WalkGate
    }
}

/// Metadata describing a zone in the multi-world topology.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoneDescriptor {
    pub zone_id: String,
    pub display_name: String,
    pub world: String,
    pub aliases: Vec<String>,
    pub is_safe_hub: bool,
    pub has_sidewalks: bool,
}

/// Directed or bidirectional connection between two zones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZonePortalLink {
    pub from_zone: String,
    pub to_zone: String,
    pub transition_kind: ZoneTransitionKind,
    pub portal_coords: Option<(f64, f64, f64)>,
    pub sidewalk_approach: Vec<(f64, f64, f64)>,
    pub required_prompt: Option<String>,
    #[serde(default = "default_cost")]
    pub cost: f64,
    #[serde(default = "default_true")]
    pub bidirectional: bool,
}

impl Default for ZonePortalLink {
    fn default() -> Self {
        Self {
            from_zone: String::new(),
            to_zone: String::new(),
            transition_kind: ZoneTransitionKind::WalkGate,
            portal_coords: None,
            sidewalk_approach: Vec::new(),
            required_prompt: None,
            cost: 10.0,
            bidirectional: true,
        }
    }
}

/// Softcoded NPC, boss sigil, trainer, vendor, or patrol landmark inside a zone.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PackSpatialAnchor {
    pub anchor_id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub zone: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub is_npc: bool,
    pub is_sigil: bool,
    pub required_prompt: Option<String>,
    pub corridor_waypoints: Vec<(f64, f64, f64)>,
    pub sidewalk_waypoints: Vec<(f64, f64, f64)>,
    pub evidence_grade: CorridorGrade,
}

/// Single resolved hop in a shortest-cost multi-zone route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneHop {
    pub from_zone: String,
    pub to_zone: String,
    pub transition_kind: ZoneTransitionKind,
    pub portal_coords: Option<(f64, f64, f64)>,
    pub sidewalk_approach: Vec<(f64, f64, f64)>,
    pub required_prompt: Option<String>,
    pub hop_cost: f64,
}

/// Softcoded multi-world topology and anchor pack (`world_topology.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldTopologyPack {
    pub pack_id: String,
    #[serde(default = "default_version")]
    pub version: u32,
    pub zones: Vec<ZoneDescriptor>,
    pub links: Vec<ZonePortalLink>,
    pub anchors: Vec<PackSpatialAnchor>,
}

impl Default for WorldTopologyPack {
    fn default() -> Self {
        Self::w101_default()
    }
}

impl WorldTopologyPack {
    /// Canonical baseline Wizard101 multi-world topology (Wizard City streets/interiors,
    /// Ravenwood/Nightside trainers, Bazaar, Aquila/Olympus, Darkmoor, Arcanum, and Arc 1–4 Spiral Door hubs).
    pub fn w101_default() -> Self {
        let zones = vec![
            ZoneDescriptor {
                zone_id: "COMMONS".to_string(),
                display_name: "The Commons".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "Commons".to_string(),
                    "WizardCity/WC_Hub".to_string(),
                    "WizardCity_Commons".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "RAVENWOOD".to_string(),
                display_name: "Ravenwood".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Ravenwood".to_string(),
                    "WizardCity_Ravenwood".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "HEADMASTERS_OFFICE".to_string(),
                display_name: "Headmaster's Office".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "HeadmasterOffice".to_string(),
                    "WizardCity/Interiors/WC_Headmistress_House".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "WORLD_TREE".to_string(),
                display_name: "Bartleby / World Tree".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "World Tree".to_string(),
                    "Spiral Door".to_string(),
                    "WizardCity/WC_Ravenwood_Teleporter".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "NIGHTSIDE".to_string(),
                display_name: "Nightside".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec!["WizardCity/WC_NightSide".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "SCHOOL_OF_DEATH".to_string(),
                display_name: "Death School".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec!["WizardCity/Interiors/WC_SchoolDeath".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "SHOPPING_DISTRICT".to_string(),
                display_name: "Shopping District".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Shop_Area".to_string(),
                    "WizardCity_ShoppingDistrict".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "OLDE_TOWN".to_string(),
                display_name: "Olde Town".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Streets/WC_OldeTown".to_string(),
                    "WizardCity_OldeTown".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "BAZAAR".to_string(),
                display_name: "Bazaar".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "The Bazaar".to_string(),
                    "WizardCity/WC_Streets/Interiors/WC_OldeTown_AuctionHouse".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "PET_PAVILION".to_string(),
                display_name: "Pet Pavilion".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec!["WizardCity/WC_Streets/Interiors/WC_PET_Park".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "GOLEM_COURT".to_string(),
                display_name: "Golem Court".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Golem_Tower".to_string(),
                    "WizardCity_GolemCourt".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "UNICORN_WAY".to_string(),
                display_name: "Unicorn Way".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Streets/WC_Unicorn".to_string(),
                    "WizardCity_UnicornWay".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "CYCLOPS_LANE".to_string(),
                display_name: "Cyclops Lane".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Streets/WC_Cyclops".to_string(),
                    "WizardCity_CyclopsLane".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "FIRECAT_ALLEY".to_string(),
                display_name: "Firecat Alley".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Streets/WC_Firecat".to_string(),
                    "WizardCity_FirecatAlley".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "TRITON_AVENUE".to_string(),
                display_name: "Triton Avenue".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_Streets/WC_Triton".to_string(),
                    "WizardCity_TritonAvenue".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "COLOSSUS_BOULEVARD".to_string(),
                display_name: "Colossus Boulevard".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec!["WizardCity/WC_Streets/WC_Colossus".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "AQUILA".to_string(),
                display_name: "Garden of Hesperides".to_string(),
                world: "Aquila".to_string(),
                aliases: vec!["Aquila/AQ_Z00_Hub".to_string(), "Mount Olympus".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "DARKMOOR".to_string(),
                display_name: "Castle Darkmoor".to_string(),
                world: "Darkmoor".to_string(),
                aliases: vec!["G14_DM/DM_Z01_CastleDarkmoor".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ARCANUM".to_string(),
                display_name: "The Arcanum".to_string(),
                world: "Arcanum".to_string(),
                aliases: vec!["Arcanum".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_BASE_CAMP".to_string(),
                display_name: "Celestia Base Camp".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Celestia".to_string(), "Survey Camp".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KROKOTOPIA_OASIS".to_string(),
                display_name: "The Oasis".to_string(),
                world: "Krokotopia".to_string(),
                aliases: vec!["Krokotopia".to_string(), "Oasis".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MARLEYBONE_REGENT_SQUARE".to_string(),
                display_name: "Regent Square".to_string(),
                world: "Marleybone".to_string(),
                aliases: vec!["Marleybone".to_string(), "Regent Square".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_BASTION".to_string(),
                display_name: "Bastion".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec!["Khrysalis/KR_Z00_Hub".to_string(), "Khrysalis".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
        ];

        let mut links = vec![
            link(
                "COMMONS",
                "RAVENWOOD",
                ZoneTransitionKind::WalkGate,
                Some((0.0, 1200.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "COMMONS",
                "HEADMASTERS_OFFICE",
                ZoneTransitionKind::WalkGate,
                Some((180.0, 950.0, 0.0)),
                None,
                6.0,
            ),
            link(
                "COMMONS",
                "UNICORN_WAY",
                ZoneTransitionKind::WalkGate,
                Some((650.0, 320.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "COMMONS",
                "SHOPPING_DISTRICT",
                ZoneTransitionKind::WalkGate,
                Some((-700.0, 210.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "COMMONS",
                "GOLEM_COURT",
                ZoneTransitionKind::WalkGate,
                Some((-420.0, -680.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "COMMONS",
                "PET_PAVILION",
                ZoneTransitionKind::WalkGate,
                Some((510.0, -540.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "COMMONS",
                "NIGHTSIDE",
                ZoneTransitionKind::WalkGate,
                Some((-120.0, 1180.0, -40.0)),
                None,
                9.0,
            ),
            link(
                "NIGHTSIDE",
                "SCHOOL_OF_DEATH",
                ZoneTransitionKind::WalkGate,
                Some((0.0, -240.0, -60.0)),
                None,
                5.0,
            ),
            link(
                "NIGHTSIDE",
                "DARKMOOR",
                ZoneTransitionKind::WalkGate,
                Some((160.0, -310.0, -60.0)),
                None,
                12.0,
            ),
            link(
                "RAVENWOOD",
                "WORLD_TREE",
                ZoneTransitionKind::WalkGate,
                Some((0.0, 0.0, 0.0)),
                Some("World Gate"),
                6.0,
            ),
            link(
                "SHOPPING_DISTRICT",
                "OLDE_TOWN",
                ZoneTransitionKind::WalkGate,
                Some((-980.0, 40.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "SHOPPING_DISTRICT",
                "COLOSSUS_BOULEVARD",
                ZoneTransitionKind::WalkGate,
                Some((-520.0, 640.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "OLDE_TOWN",
                "BAZAAR",
                ZoneTransitionKind::WalkGate,
                Some((-340.0, -220.0, 0.0)),
                None,
                6.0,
            ),
            link(
                "OLDE_TOWN",
                "TRITON_AVENUE",
                ZoneTransitionKind::WalkGate,
                Some((420.0, 510.0, 10.0)),
                None,
                9.0,
            ),
            link(
                "OLDE_TOWN",
                "CYCLOPS_LANE",
                ZoneTransitionKind::WalkGate,
                Some((-610.0, 180.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "OLDE_TOWN",
                "FIRECAT_ALLEY",
                ZoneTransitionKind::WalkGate,
                Some((-450.0, -620.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "CYCLOPS_LANE",
                "AQUILA",
                ZoneTransitionKind::TransportNpc,
                Some((310.0, -410.0, 0.0)),
                Some("Romulus"),
                10.0,
            ),
        ];

        // Spiral Door World Gate connections across Worlds
        for world_hub in [
            "KROKOTOPIA_OASIS",
            "MARLEYBONE_REGENT_SQUARE",
            "CELESTIA_BASE_CAMP",
            "KHRYSALIS_BASTION",
            "ARCANUM",
        ] {
            links.push(link(
                "WORLD_TREE",
                world_hub,
                ZoneTransitionKind::WorldGateSpiralDoor,
                Some((45.0, 15.0, 0.0)),
                Some("World Gate"),
                12.0,
            ));
        }

        let anchors = vec![
            PackSpatialAnchor {
                anchor_id: "npc.merle_ambrose".to_string(),
                name: "Merle Ambrose".to_string(),
                aliases: vec!["Headmaster Ambrose".to_string()],
                zone: "HEADMASTERS_OFFICE".to_string(),
                x: 0.0,
                y: 50.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Merle Ambrose".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "trainer.dworgyn".to_string(),
                name: "Dworgyn".to_string(),
                aliases: vec!["TrainFeintLv26".to_string(), "Death Professor".to_string()],
                zone: "SCHOOL_OF_DEATH".to_string(),
                x: 0.0,
                y: 120.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Dworgyn".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "vendor.elrik_dalsgaard".to_string(),
                name: "Elik Silverfist".to_string(),
                aliases: vec!["Bazaar Counter".to_string(), "Bazaar".to_string()],
                zone: "BAZAAR".to_string(),
                x: 0.0,
                y: 180.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Elik Silverfist".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.mount_olympus".to_string(),
                name: "Mount Olympus".to_string(),
                aliases: vec![
                    "FarmSkyIronHastaLv30".to_string(),
                    "Zeus Sky Father".to_string(),
                    "Ares Savage Spear".to_string(),
                ],
                zone: "AQUILA".to_string(),
                x: 240.0,
                y: 620.0,
                z: 35.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Mount Olympus".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "npc.lady_oriel".to_string(),
                name: "Lady Oriel".to_string(),
                aliases: Vec::new(),
                zone: "UNICORN_WAY".to_string(),
                x: 1120.0,
                y: -310.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Lady Oriel".to_string()),
                corridor_waypoints: vec![(300.0, -80.0, 0.0), (750.0, -210.0, 0.0)],
                sidewalk_waypoints: vec![(300.0, -145.0, 0.0), (750.0, -275.0, 0.0)],
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "trainer.arcanum_sun".to_string(),
                name: "Qyburn Stellargaze".to_string(),
                aliases: vec!["TrainEpicLv110".to_string()],
                zone: "ARCANUM".to_string(),
                x: -180.0,
                y: 260.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Qyburn Stellargaze".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
        ];

        Self {
            pack_id: "w101.topology.default".to_string(),
            version: 1,
            zones,
            links,
            anchors,
        }
    }

    /// Merges a workspace/game-pack `world_topology.json` overlay on top of `self`.
    pub fn merge(&mut self, overlay: WorldTopologyPack) {
        if !overlay.pack_id.is_empty() {
            self.pack_id = overlay.pack_id;
        }
        self.version = self.version.max(overlay.version);

        for z in overlay.zones {
            let key = norm_token(&z.zone_id);
            if let Some(existing) = self
                .zones
                .iter_mut()
                .find(|e| norm_token(&e.zone_id) == key)
            {
                *existing = z;
            } else {
                self.zones.push(z);
            }
        }

        for l in overlay.links {
            let f = norm_token(&l.from_zone);
            let t = norm_token(&l.to_zone);
            if let Some(existing) = self
                .links
                .iter_mut()
                .find(|e| norm_token(&e.from_zone) == f && norm_token(&e.to_zone) == t)
            {
                *existing = l;
            } else {
                self.links.push(l);
            }
        }

        for a in overlay.anchors {
            self.upsert_distilled_anchor(a);
        }
    }

    /// Inserts or updates a newly distilled anchor (e.g. learned from Tier-2 Quest Arrow arrival).
    pub fn upsert_distilled_anchor(&mut self, anchor: PackSpatialAnchor) {
        let id_key = norm_token(&anchor.anchor_id);
        let name_key = norm_token(&anchor.name);
        let zone_key = norm_token(&anchor.zone);
        if let Some(existing) = self.anchors.iter_mut().find(|e| {
            (!id_key.is_empty() && norm_token(&e.anchor_id) == id_key)
                || (norm_token(&e.name) == name_key && norm_token(&e.zone) == zone_key)
        }) {
            *existing = anchor;
        } else {
            self.anchors.push(anchor);
        }
    }

    /// Resolves any zone ID, internal path, or display name to its canonical `zone_id`.
    pub fn resolve_zone(&self, raw: &str) -> String {
        let needle = norm_token(raw);
        if needle.is_empty() {
            return "COMMONS".to_string();
        }
        for z in &self.zones {
            if norm_token(&z.zone_id) == needle
                || norm_token(&z.display_name) == needle
                || z.aliases.iter().any(|al| norm_token(al) == needle)
            {
                return z.zone_id.clone();
            }
        }
        raw.trim().to_ascii_uppercase().replace(' ', "_")
    }

    pub fn get_zone(&self, zone_or_alias: &str) -> Option<&ZoneDescriptor> {
        let canon = self.resolve_zone(zone_or_alias);
        self.zones.iter().find(|z| z.zone_id == canon)
    }

    /// Looks up a spatial anchor by name, ID, or alias (preferring `preferred_zone` when given
    /// and skipping `CorridorGrade::Blocked` anchors if an unblocked alternative exists).
    pub fn find_anchor(
        &self,
        target_name: &str,
        preferred_zone: Option<&str>,
    ) -> Option<&PackSpatialAnchor> {
        let needle = norm_token(target_name);
        if needle.is_empty() {
            return None;
        }
        let pref_canon = preferred_zone.map(|z| self.resolve_zone(z));
        let matches: Vec<&PackSpatialAnchor> = self
            .anchors
            .iter()
            .filter(|a| {
                norm_token(&a.name) == needle
                    || norm_token(&a.anchor_id) == needle
                    || a.aliases.iter().any(|al| norm_token(al) == needle)
            })
            .collect();

        if let Some(ref pz) = pref_canon {
            if let Some(hit) = matches.iter().copied().find(|a| {
                self.resolve_zone(&a.zone) == *pz && a.evidence_grade != CorridorGrade::Blocked
            }) {
                return Some(hit);
            }
        }
        matches
            .iter()
            .copied()
            .find(|a| a.evidence_grade != CorridorGrade::Blocked)
            .or_else(|| matches.first().copied())
    }

    /// Computes shortest-cost topological zone path from `from_zone` to `to_zone`, excluding `blocked_edges`.
    pub fn shortest_zone_path(
        &self,
        from_zone: &str,
        to_zone: &str,
        blocked_edges: &[(String, String)],
    ) -> Option<(Vec<ZoneHop>, f64)> {
        let start = self.resolve_zone(from_zone);
        let goal = self.resolve_zone(to_zone);
        if start == goal {
            return Some((Vec::new(), 0.0));
        }

        let is_blocked = |u: &str, v: &str| {
            blocked_edges
                .iter()
                .any(|(bu, bv)| self.resolve_zone(bu) == u && self.resolve_zone(bv) == v)
        };

        // Adjacency build
        let mut adj: BTreeMap<String, Vec<ZoneHop>> = BTreeMap::new();
        for l in &self.links {
            let u = self.resolve_zone(&l.from_zone);
            let v = self.resolve_zone(&l.to_zone);
            let c = l.cost.max(0.1);
            if !is_blocked(&u, &v) {
                adj.entry(u.clone()).or_default().push(ZoneHop {
                    from_zone: u.clone(),
                    to_zone: v.clone(),
                    transition_kind: l.transition_kind,
                    portal_coords: l.portal_coords,
                    sidewalk_approach: l.sidewalk_approach.clone(),
                    required_prompt: l.required_prompt.clone(),
                    hop_cost: c,
                });
            }
            if l.bidirectional && !is_blocked(&v, &u) {
                adj.entry(v.clone()).or_default().push(ZoneHop {
                    from_zone: v,
                    to_zone: u,
                    transition_kind: l.transition_kind,
                    portal_coords: None, // Reverse portal coords resolved in destination zone or via Tier-2 arrow
                    sidewalk_approach: Vec::new(),
                    required_prompt: l.required_prompt.clone(),
                    hop_cost: c,
                });
            }
        }

        // Dijkstra shortest path
        let mut dist: BTreeMap<String, f64> = BTreeMap::new();
        let mut prev: BTreeMap<String, ZoneHop> = BTreeMap::new();
        let mut unvisited: Vec<String> = adj.keys().cloned().collect();
        if !unvisited.contains(&start) {
            unvisited.push(start.clone());
        }
        if !unvisited.contains(&goal) {
            unvisited.push(goal.clone());
        }
        dist.insert(start.clone(), 0.0);

        while !unvisited.is_empty() {
            let Some((best_idx, u)) = unvisited
                .iter()
                .enumerate()
                .filter_map(|(i, z)| dist.get(z).map(|&d| (i, z.clone(), d)))
                .min_by(|a, b| a.2.total_cmp(&b.2))
                .map(|(i, z, _)| (i, z))
            else {
                break;
            };
            unvisited.swap_remove(best_idx);
            if u == goal {
                break;
            }
            let d_u = dist[&u];
            if let Some(neighbors) = adj.get(&u) {
                for hop in neighbors {
                    let next_d = d_u + hop.hop_cost;
                    let better = dist.get(&hop.to_zone).map_or(true, |&old| next_d < old);
                    if better {
                        dist.insert(hop.to_zone.clone(), next_d);
                        prev.insert(hop.to_zone.clone(), hop.clone());
                        if !unvisited.contains(&hop.to_zone) {
                            unvisited.push(hop.to_zone.clone());
                        }
                    }
                }
            }
        }

        let total_cost = *dist.get(&goal)?;
        let mut hops = Vec::new();
        let mut cur = goal;
        while cur != start {
            let step = prev.get(&cur)?.clone();
            cur = step.from_zone.clone();
            hops.push(step);
        }
        hops.reverse();
        Some((hops, total_cost))
    }
}

fn link(
    from: &str,
    to: &str,
    kind: ZoneTransitionKind,
    coords: Option<(f64, f64, f64)>,
    prompt: Option<&str>,
    cost: f64,
) -> ZonePortalLink {
    ZonePortalLink {
        from_zone: from.to_string(),
        to_zone: to.to_string(),
        transition_kind: kind,
        portal_coords: coords,
        sidewalk_approach: Vec::new(),
        required_prompt: prompt.map(|s| s.to_string()),
        cost,
        bidirectional: true,
    }
}

pub(crate) fn norm_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
