//! `world_topology_pack`: Softcoded, multi-world topological atlas and spatial anchor pack.
//!
//! Unifies Wizard101 inter-zone portals, World Gate / Spiral Door links, Arcanum/Aquila hubs,
//! NPC/sigil anchors, sidewalk vs. center-lane corridors, and empirical corridor evidence grades
//! into a JSON-serializable pack (`world_topology.json`) loadable via `OnboardingRegistry` and
//! `MaelstromDataHub`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.world.topology",
        inputs: &["zone-name", "anchor-query"],
        outputs: &["zone-path", "anchor"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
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
            // Expanded Arc 1 - Arc 3 Zones & Hubs
            ZoneDescriptor {
                zone_id: "HOME".to_string(),
                display_name: " Dormitory / Castle Home".trim().to_string(),
                world: "Housing".to_string(),
                aliases: vec![
                    "Dormitory".to_string(),
                    "My Home".to_string(),
                    "Garden".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "SUNKEN_CITY".to_string(),
                display_name: "Sunken City".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec!["WizardCity/WC_Streets/WC_SunkenCity".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "CRAB_ALLEY".to_string(),
                display_name: "Crab Alley".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "WizardCity/WC_CrabAlley".to_string(),
                    "CrabAlley_Waterworks".to_string(),
                    "Waterworks".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "KROKOSPHINX".to_string(),
                display_name: "Krokosphinx".to_string(),
                world: "Krokotopia".to_string(),
                aliases: vec![
                    "Krokotopia_Krokosphinx".to_string(),
                    "Balance Tree".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "TOMB_OF_STORMS".to_string(),
                display_name: "Tomb of Storms".to_string(),
                world: "Krokotopia".to_string(),
                aliases: vec!["Krokotopia_TombOfStorms".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "HYDE_PARK".to_string(),
                display_name: "Hyde Park".to_string(),
                world: "Marleybone".to_string(),
                aliases: vec!["Marleybone_HydePark".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "BIG_BEN".to_string(),
                display_name: "Big Ben".to_string(),
                world: "Marleybone".to_string(),
                aliases: vec!["Counterweight".to_string(), "Meowiarty".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MOOSHU_JADE_PALACE".to_string(),
                display_name: "Jade Palace".to_string(),
                world: "MooShu".to_string(),
                aliases: vec!["MooShu".to_string(), "Jade Palace".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "DRAGONSPYRE_BASILICA".to_string(),
                display_name: "The Basilica".to_string(),
                world: "Dragonspyre".to_string(),
                aliases: vec!["Dragonspyre".to_string(), "Basilica".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "THE_ATHENAEUM".to_string(),
                display_name: "The Athenaeum".to_string(),
                world: "Dragonspyre".to_string(),
                aliases: vec!["Athenaeum".to_string(), "Loremaster".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "CROWN_OF_FIRE".to_string(),
                display_name: "Crown of Fire".to_string(),
                world: "Dragonspyre".to_string(),
                aliases: vec!["Great Spyre".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "GRIZZLEHEIM_NORTHGUARD".to_string(),
                display_name: "Northguard".to_string(),
                world: "Grizzleheim".to_string(),
                aliases: vec!["Grizzleheim".to_string(), "Northguard".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "WINTERTUSK_SUDRILUND".to_string(),
                display_name: "Sudrilund".to_string(),
                world: "Grizzleheim".to_string(),
                aliases: vec![
                    "Wintertusk".to_string(),
                    "Sudrilund".to_string(),
                    "Vestrilund".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "FLOATING_LAND".to_string(),
                display_name: "The Floating Land".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Floating Land".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_BAOBAB".to_string(),
                display_name: "Baobab Crossroads".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec![
                    "Zafaria".to_string(),
                    "Baobab".to_string(),
                    "Zafaria_DrumJungle".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRROR_LAKE".to_string(),
                display_name: "Mirror Lake".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec!["Zafaria_MirrorLake".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_CALIBURN".to_string(),
                display_name: "Caliburn".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["Avalon".to_string(), "Caliburn".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_ZOCALO".to_string(),
                display_name: "The Zocalo".to_string(),
                world: "Azteca".to_string(),
                aliases: vec![
                    "Azteca".to_string(),
                    "Zocalo".to_string(),
                    "Three Points".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "TARTARUS".to_string(),
                display_name: "Tartarus".to_string(),
                world: "Aquila".to_string(),
                aliases: vec!["Aquila_Tartarus".to_string()],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            // Expanded Arc 2 Story Zones (Celestia, Zafaria, Avalon, Azteca, Khrysalis)
            ZoneDescriptor {
                zone_id: "CELESTIA_SURVEY_CAMP".to_string(),
                display_name: "Survey Camp".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Celestia Survey Camp".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_DISTRICT_OF_THE_STARS".to_string(),
                display_name: "District of the Stars".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["District of the Stars".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_GROTTO".to_string(),
                display_name: "The Grotto".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["The Grotto".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_STORMRIVEN".to_string(),
                display_name: "Stormriven".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Stormriven".to_string(), "Stormriven Hall".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_SCIENCE_CENTER".to_string(),
                display_name: "Science Center".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Science Center".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_CRUSTACEAN_EMPIRE".to_string(),
                display_name: "Crustacean Empire".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Crustacean Empire".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_STELLARIUM".to_string(),
                display_name: "The Stellarium".to_string(),
                world: "Celestia".to_string(),
                aliases: vec![
                    "The Stellarium".to_string(),
                    "The Chancel".to_string(),
                    "The Lunarium".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CELESTIA_TRIAL_OF_THE_SPHERES".to_string(),
                display_name: "Trial of the Spheres".to_string(),
                world: "Celestia".to_string(),
                aliases: vec!["Trial of the Spheres".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_SAVANNAH".to_string(),
                display_name: "Savannah".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec!["Savannah".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_WATERFRONT".to_string(),
                display_name: "Waterfront".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec!["Waterfront".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_STONE_TOWN".to_string(),
                display_name: "Stone Town".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec!["Stone Town".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_ZAMUNDA".to_string(),
                display_name: "Zamunda".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec!["Zamunda".to_string(), "Zamunda Outskirts".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_DRUM_JUNGLE".to_string(),
                display_name: "Drum Jungle".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec![
                    "Drum Jungle".to_string(),
                    "Baobab Market".to_string(),
                    "Baobab Crown".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "ZAFARIA_ELEPHANT_GRAVEYARD".to_string(),
                display_name: "Elephant Graveyard".to_string(),
                world: "Zafaria".to_string(),
                aliases: vec![
                    "Elephant Graveyard".to_string(),
                    "Shining Mountain".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_HIGH_ROAD".to_string(),
                display_name: "High Road".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["High Road".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_ABBEY_ROAD".to_string(),
                display_name: "Abbey Road".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["Abbey Road".to_string(), "Caer Lyon".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_THE_WILD".to_string(),
                display_name: "The Wild".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["The Wild".to_string(), "Deepwater".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_THE_WYRD".to_string(),
                display_name: "The Wyrd".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["The Wyrd".to_string(), "Crystal Caves".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_DUN_DARA".to_string(),
                display_name: "Dun Dara".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["Dun Dara".to_string(), "Ghost Avalon".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_LAKE_SHORE".to_string(),
                display_name: "Lake Shore".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["Lake Shore".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_OUTER_YARD".to_string(),
                display_name: "Outer Yard".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["Outer Yard".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AVALON_KEEP_OF_GANELON".to_string(),
                display_name: "Keep of Ganelon".to_string(),
                world: "Avalon".to_string(),
                aliases: vec!["Keep of Ganelon".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_THREE_POINTS".to_string(),
                display_name: "Three Points Sanctuary".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Zultun Dock".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_CENOTE".to_string(),
                display_name: "Cenote".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Cenote".to_string(), "Alto Alto".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_MANGROVE_MARSH".to_string(),
                display_name: "Mangrove Marsh".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Mangrove Marsh".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_SALTMEADOW_SWAMP".to_string(),
                display_name: "Saltmeadow Swamp".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Saltmeadow Swamp".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_TIERRA_DE_BREA".to_string(),
                display_name: "Tierra de Brea".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Tierra de Brea".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_CLOUDBURST_FOREST".to_string(),
                display_name: "Cloudburst Forest".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Cloudburst Forest".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_TWIN_GIANTS".to_string(),
                display_name: "Twin Giants".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Twin Giants".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_PITCH_BLACK_LAKE".to_string(),
                display_name: "Pitch Black Lake".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Pitch Black Lake".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_FLOATING_MOUNTAINS".to_string(),
                display_name: "Floating Mountains".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Floating Mountains".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "AZTECA_XIBALBA".to_string(),
                display_name: "Xibalba".to_string(),
                world: "Azteca".to_string(),
                aliases: vec!["Xibalba".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_SILENT_MARKET".to_string(),
                display_name: "Silent Market".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec!["Silent Market".to_string(), "Moon Cliffs".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_LAST_WOOD".to_string(),
                display_name: "Last Wood".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec!["Last Wood".to_string(), "Tyrian Gorge".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_FORT_RACHIAS".to_string(),
                display_name: "Fort Rachias".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec![
                    "Fort Rachias".to_string(),
                    "Crescent Beach".to_string(),
                    "Ruined Alcazar".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_SARDONYX".to_string(),
                display_name: "Sardonyx".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec![
                    "Sardonyx".to_string(),
                    "Radiance Reborn".to_string(),
                    "Kondha Desert".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_THE_HIVE".to_string(),
                display_name: "The Hive".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec!["The Hive".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KHRYSALIS_SHADOW_PALACE".to_string(),
                display_name: "Shadow Palace".to_string(),
                world: "Khrysalis".to_string(),
                aliases: vec!["Shadow Palace".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            // Expanded Arc 3 (Polaris, Mirage, Empyrea) & Arc 4 / Endgame (Catacombs, Karamelle, Lemuria, Novus, Wallaru)
            ZoneDescriptor {
                zone_id: "CATACOMBS".to_string(),
                display_name: "The Catacombs".to_string(),
                world: "WizardCity".to_string(),
                aliases: vec![
                    "Catacombs".to_string(),
                    "Abandoned House".to_string(),
                    "WizardCity/WC_Catacombs".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_WALRUSKBERG".to_string(),
                display_name: "Walruskberg".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Polaris".to_string(),
                    "Walruskberg".to_string(),
                    "Polaris/PL_Z00_Hub".to_string(),
                    "Clovis' Headquarters".to_string(),
                    "First Precinct".to_string(),
                    "Imperial Palace".to_string(),
                    "Walruskberg Armory".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_WALRUSKBERG_HARBOR".to_string(),
                display_name: "Walruskberg Harbor".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Walruskberg Harbor".to_string(),
                    "Sea Chicken".to_string(),
                    "Torcido's Office".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_THE_BASSTILLE".to_string(),
                display_name: "The Basstille".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "The Basstille".to_string(),
                    "Basstille".to_string(),
                    "Cell Block A".to_string(),
                    "Cell Block B".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_FRIGID_MAW".to_string(),
                display_name: "Frigid Maw".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Frigid Maw".to_string(),
                    "Frigid Mine Docks".to_string(),
                    "Cave of Sundered Seam".to_string(),
                    "Lair of the Pit Boss".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_RIVER_OF_FROZEN_TEARS".to_string(),
                display_name: "River of Frozen Tears".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "River of Frozen Tears".to_string(),
                    "Omen's Hideout".to_string(),
                    "Sunless Shrine".to_string(),
                    "Alorna's Cave".to_string(),
                    "Lord Groff's Cave".to_string(),
                    "Cave of the Shattered Sky".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_FORLORN_TAYG".to_string(),
                display_name: "Forlorn Tayg".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Forlorn Tayg".to_string(),
                    "Statue Garden".to_string(),
                    "Cold Clearing".to_string(),
                    "Sunken Tower".to_string(),
                    "Bridge Control Room".to_string(),
                    "Bullhemoth Cave".to_string(),
                    "Cave of the Broken Land".to_string(),
                    "Scary Monster Lair".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_KATABA_ICEBLOCK".to_string(),
                display_name: "Kataba IceBlock".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Kataba IceBlock".to_string(),
                    "Cold Steel Vault".to_string(),
                    "Titan Forge".to_string(),
                    "Kalypso".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_URVILLE_STATION".to_string(),
                display_name: "Urville Station".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Urville Station".to_string(),
                    "The Kennels".to_string(),
                    "Commandant's Quarters".to_string(),
                    "Solitary Confinement Cave".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "POLARIS_BOREALIS_PEAKS".to_string(),
                display_name: "Borealis Peaks".to_string(),
                world: "Polaris".to_string(),
                aliases: vec![
                    "Borealis Peaks".to_string(),
                    "Horizon Hold".to_string(),
                    "Breathing Cave".to_string(),
                    "Jeweled Slopes".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "TITANS_JAW".to_string(),
                display_name: "Titan's Jaw".to_string(),
                world: "Polaris".to_string(),
                aliases: vec!["Titans Jaw".to_string(), "Rasputin".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_CARAVAN".to_string(),
                display_name: "Caravan".to_string(),
                world: "Mirage".to_string(),
                aliases: vec![
                    "Mirage".to_string(),
                    "Caravan".to_string(),
                    "Mirage/MR_Z00_Hub".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_ALKALI_BARROWS".to_string(),
                display_name: "Alkali Barrows".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Alkali Barrows".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_RUBAL_WASTES".to_string(),
                display_name: "Rubal Wastes".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Rubal Wastes".to_string(), "Baron's Retreat".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_AGGROBAH".to_string(),
                display_name: "Aggrobah".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Aggrobah".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_THIEVES_DEN".to_string(),
                display_name: "Thieves' Den".to_string(),
                world: "Mirage".to_string(),
                aliases: vec![
                    "Thieves' Den".to_string(),
                    "The UnderDen".to_string(),
                    "Ali Baboon's Private Lounge".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_YAKHAL_MOUNTAIN".to_string(),
                display_name: "Yakhal Mountain".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Yakhal Mountain".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_CATERWAUL_CANYONS".to_string(),
                display_name: "Caterwaul Canyons".to_string(),
                world: "Mirage".to_string(),
                aliases: vec![
                    "Caterwaul Canyons".to_string(),
                    "Ghost Maze".to_string(),
                    "Traitor's Cave".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_ISTANBOA".to_string(),
                display_name: "Istanboa".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Istanboa".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_EEREM_PALACE".to_string(),
                display_name: "Eerem Palace".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Eerem Palace".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "MIRAGE_ZRUVAN_GROTTO".to_string(),
                display_name: "Zruvan Grotto".to_string(),
                world: "Mirage".to_string(),
                aliases: vec!["Zruvan Grotto".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "CHRONOVERGE".to_string(),
                display_name: "The Chronoverge".to_string(),
                world: "Mirage".to_string(),
                aliases: vec![
                    "Chronoverge".to_string(),
                    "Sands of Time".to_string(),
                    "Chapter Hall".to_string(),
                    "West Time Dunes".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_AERIAL_SHORES".to_string(),
                display_name: "Aerial Shores".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec![
                    "Empyrea".to_string(),
                    "Aerial Shores".to_string(),
                    "Aeriel Shores".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_AERIEL_JUNGLE".to_string(),
                display_name: "Aeriel Jungle".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Aeriel Jungle".to_string(), "Caleban's Fort".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_ZANADU".to_string(),
                display_name: "Zanadu".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec![
                    "Zanadu".to_string(),
                    "Corporal Tenni'syn Stone Key Room".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_OUTER_ATHANOR".to_string(),
                display_name: "Outer Athanor".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Outer Athanor".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_INNER_ATHANOR".to_string(),
                display_name: "Inner Athanor".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Inner Athanor".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_CHAOS_JUNGLE".to_string(),
                display_name: "Chaos Jungle".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Chaos Jungle".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_SEPIDIOUS".to_string(),
                display_name: "Sepidious".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Sepidious".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_SW_AERO_PLAINS".to_string(),
                display_name: "Southwest Aero Plains".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec![
                    "Southwest Aero Plains".to_string(),
                    "Dark Cloud Base".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_NE_AERO_PLAINS".to_string(),
                display_name: "Northeast Aero Plains".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Northeast Aero Plains".to_string(), "Troll Den".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_SAMSARA_VILLAGE".to_string(),
                display_name: "Samsara Village".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Samsara Village".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_VELO_CITY".to_string(),
                display_name: "Velo City".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Velo City".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_NEXUS".to_string(),
                display_name: "Nexus".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Nexus".to_string(), "Dream Hive".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "EMPYREA_NIMBUS_CITADEL".to_string(),
                display_name: "Nimbus Citadel".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec![
                    "Nimbus Citadel".to_string(),
                    "Control Room (Nimbus Citadel)".to_string(),
                    "Audience Chamber (Nimbus Citadel)".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "HUSK".to_string(),
                display_name: "The Husk".to_string(),
                world: "Empyrea".to_string(),
                aliases: vec!["Husk".to_string(), "Storm Titan".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KARAMELLE_CITY".to_string(),
                display_name: "Karamelle City".to_string(),
                world: "Karamelle".to_string(),
                aliases: vec![
                    "Karamelle".to_string(),
                    "Sweetzburg".to_string(),
                    "Candy Cave".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "KARAMELLE_SWEETZBURG".to_string(),
                display_name: "Sweetzburg".to_string(),
                world: "Karamelle".to_string(),
                aliases: vec!["Sweetzburg Sector".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "KARAMELLE_NIBELHEIM".to_string(),
                display_name: "Nibelheim".to_string(),
                world: "Karamelle".to_string(),
                aliases: vec!["Nibelheim Mine".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KARAMELLE_BLACK_LICORICE_FOREST".to_string(),
                display_name: "Black Licorice Forest".to_string(),
                world: "Karamelle".to_string(),
                aliases: vec!["Licorice Forest".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "KARAMELLE_GOBBLERTON".to_string(),
                display_name: "Gobblerton".to_string(),
                world: "Karamelle".to_string(),
                aliases: vec!["Gobblerton Village".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "GUTENSTADT".to_string(),
                display_name: "Gutenstadt".to_string(),
                world: "Karamelle".to_string(),
                aliases: vec!["Aberrant Paradox".to_string(), "Copy Qhat".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "LEMURIA_TELOS".to_string(),
                display_name: "Telos".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec![
                    "Lemuria".to_string(),
                    "Telos".to_string(),
                    "Heap".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "LEMURIA_WILDLANDS".to_string(),
                display_name: "The Wildlands".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec!["Wildlands".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "LEMURIA_MANDORIA".to_string(),
                display_name: "Mandoria".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec!["Mandoria Jungle".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "LEMURIA_URSANIA".to_string(),
                display_name: "Ursania".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec!["Ursania Village".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "LEMURIA_NIGHT_FOREST".to_string(),
                display_name: "Night Forest".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec!["Night Forest Outpost".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "LEMURIA_HEAP".to_string(),
                display_name: "Heap".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec!["Heap District".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "HALL_OF_HEROES".to_string(),
                display_name: "Hall of Heroes".to_string(),
                world: "Lemuria".to_string(),
                aliases: vec!["Sky City".to_string(), "Old One's Endgame".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "NOVUS_CONATUS".to_string(),
                display_name: "Conatus".to_string(),
                world: "Novus".to_string(),
                aliases: vec![
                    "Novus".to_string(),
                    "Conatus".to_string(),
                    "Puerto Nuevo".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "NOVUS_NEW_VICORGUA".to_string(),
                display_name: "New Vicorgua".to_string(),
                world: "Novus".to_string(),
                aliases: vec!["Vicorgua".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "NOVUS_STONE_OF_HEAVEN".to_string(),
                display_name: "Stone of Heaven".to_string(),
                world: "Novus".to_string(),
                aliases: vec!["Stone of Heaven Spire".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "NOVUS_PUERTO_NUEVO".to_string(),
                display_name: "Puerto Nuevo".to_string(),
                world: "Novus".to_string(),
                aliases: vec!["Puerto Nuevo Harbor".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "ATAVISTIC_PLATEAU".to_string(),
                display_name: "La Ville Rose".to_string(),
                world: "Novus".to_string(),
                aliases: vec![
                    "Aeon of Atavus".to_string(),
                    "Atavistic Plateau".to_string(),
                    "Manticore's Madness".to_string(),
                ],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "WALLARU_HOPE_SPRINGS".to_string(),
                display_name: "Hope Springs".to_string(),
                world: "Wallaru".to_string(),
                aliases: vec![
                    "Wallaru".to_string(),
                    "Hope Springs".to_string(),
                    "Collie Ranch".to_string(),
                ],
                is_safe_hub: true,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "WALLARU_EUCALYPTUS_HILLS".to_string(),
                display_name: "Eucalyptus Hills".to_string(),
                world: "Wallaru".to_string(),
                aliases: vec!["Eucalyptus Hills Ridge".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "WALLARU_COLLIE_RANCH".to_string(),
                display_name: "Collie Ranch".to_string(),
                world: "Wallaru".to_string(),
                aliases: vec!["Collie Ranch Outpost".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "WALLARU_BILLABONG_RESORT".to_string(),
                display_name: "Billabong Resort".to_string(),
                world: "Wallaru".to_string(),
                aliases: vec!["Billabong".to_string()],
                is_safe_hub: false,
                has_sidewalks: true,
            },
            ZoneDescriptor {
                zone_id: "WALLARU_WARINGA_ISLAND".to_string(),
                display_name: "Waringa Island".to_string(),
                world: "Wallaru".to_string(),
                aliases: vec!["Waringa".to_string()],
                is_safe_hub: false,
                has_sidewalks: false,
            },
            ZoneDescriptor {
                zone_id: "DREAMING_NIGHTMARE".to_string(),
                display_name: "The Dreaming".to_string(),
                world: "Wallaru".to_string(),
                aliases: vec![
                    "Nightmare".to_string(),
                    "Wailingaverns_Dreaming".to_string(),
                    "Outback_Dreaming".to_string(),
                ],
                is_safe_hub: false,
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
            link(
                "COMMONS",
                "HOME",
                ZoneTransitionKind::TeleporterPad,
                Some((0.0, 0.0, 0.0)),
                None,
                2.0,
            ),
            link(
                "NIGHTSIDE",
                "SUNKEN_CITY",
                ZoneTransitionKind::WalkGate,
                Some((-210.0, -180.0, -60.0)),
                None,
                7.0,
            ),
            link(
                "TRITON_AVENUE",
                "CRAB_ALLEY",
                ZoneTransitionKind::TransportNpc,
                Some((640.0, -320.0, 0.0)),
                Some("erman"),
                8.0,
            ),
            link(
                "KROKOTOPIA_OASIS",
                "KROKOSPHINX",
                ZoneTransitionKind::TransportNpc,
                Some((180.0, -140.0, 0.0)),
                Some("Rowboat"),
                8.0,
            ),
            link(
                "KROKOTOPIA_OASIS",
                "TOMB_OF_STORMS",
                ZoneTransitionKind::TransportNpc,
                Some((210.0, -160.0, 0.0)),
                Some("Rowboat"),
                8.0,
            ),
            link(
                "MARLEYBONE_REGENT_SQUARE",
                "HYDE_PARK",
                ZoneTransitionKind::WalkGate,
                Some((420.0, 0.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "MARLEYBONE_REGENT_SQUARE",
                "BIG_BEN",
                ZoneTransitionKind::SigilInstance,
                Some((0.0, 520.0, 0.0)),
                Some("Big Ben"),
                9.0,
            ),
            link(
                "DRAGONSPYRE_BASILICA",
                "THE_ATHENAEUM",
                ZoneTransitionKind::WalkGate,
                Some((0.0, 480.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "THE_ATHENAEUM",
                "CROWN_OF_FIRE",
                ZoneTransitionKind::WalkGate,
                Some((350.0, 740.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "GRIZZLEHEIM_NORTHGUARD",
                "WINTERTUSK_SUDRILUND",
                ZoneTransitionKind::WalkGate,
                Some((-480.0, 620.0, 0.0)),
                None,
                10.0,
            ),
            link(
                "CELESTIA_BASE_CAMP",
                "FLOATING_LAND",
                ZoneTransitionKind::WalkGate,
                Some((310.0, 490.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "ZAFARIA_BAOBAB",
                "MIRROR_LAKE",
                ZoneTransitionKind::WalkGate,
                Some((-390.0, 520.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "AQUILA",
                "TARTARUS",
                ZoneTransitionKind::WalkGate,
                Some((-360.0, 810.0, -40.0)),
                None,
                9.0,
            ),
            // Arc 3 & Arc 4 Inter-Zone Links
            link(
                "GOLEM_COURT",
                "CATACOMBS",
                ZoneTransitionKind::WalkGate,
                Some((-280.0, -410.0, -30.0)),
                Some("Catacombs"),
                7.0,
            ),
            link(
                "POLARIS_WALRUSKBERG",
                "POLARIS_WALRUSKBERG_HARBOR",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Walruskberg Harbor"),
                6.0,
            ),
            link(
                "POLARIS_WALRUSKBERG_HARBOR",
                "POLARIS_THE_BASSTILLE",
                ZoneTransitionKind::TransportNpc,
                None,
                Some("The Basstille"),
                8.0,
            ),
            link(
                "POLARIS_WALRUSKBERG",
                "POLARIS_FRIGID_MAW",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Frigid Maw"),
                7.0,
            ),
            link(
                "POLARIS_WALRUSKBERG",
                "POLARIS_RIVER_OF_FROZEN_TEARS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("River of Frozen Tears"),
                7.0,
            ),
            link(
                "POLARIS_RIVER_OF_FROZEN_TEARS",
                "POLARIS_FORLORN_TAYG",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Forlorn Tayg"),
                8.0,
            ),
            link(
                "POLARIS_FORLORN_TAYG",
                "POLARIS_KATABA_ICEBLOCK",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Kataba IceBlock"),
                8.0,
            ),
            link(
                "POLARIS_FORLORN_TAYG",
                "POLARIS_URVILLE_STATION",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Urville Station"),
                8.0,
            ),
            link(
                "POLARIS_URVILLE_STATION",
                "POLARIS_BOREALIS_PEAKS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Borealis Peaks"),
                8.0,
            ),
            link(
                "POLARIS_BOREALIS_PEAKS",
                "TITANS_JAW",
                ZoneTransitionKind::SigilInstance,
                None,
                Some("Horizon Hold"),
                9.0,
            ),
            link(
                "MIRAGE_CARAVAN",
                "MIRAGE_ALKALI_BARROWS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Alkali Barrows"),
                7.0,
            ),
            link(
                "MIRAGE_CARAVAN",
                "MIRAGE_RUBAL_WASTES",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Rubal Wastes"),
                7.0,
            ),
            link(
                "MIRAGE_CARAVAN",
                "MIRAGE_AGGROBAH",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Aggrobah"),
                6.0,
            ),
            link(
                "MIRAGE_AGGROBAH",
                "MIRAGE_THIEVES_DEN",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Thieves' Den"),
                7.0,
            ),
            link(
                "MIRAGE_AGGROBAH",
                "MIRAGE_ISTANBOA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Istanboa"),
                8.0,
            ),
            link(
                "MIRAGE_ALKALI_BARROWS",
                "MIRAGE_YAKHAL_MOUNTAIN",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Yakhal Mountain"),
                8.0,
            ),
            link(
                "MIRAGE_RUBAL_WASTES",
                "MIRAGE_CATERWAUL_CANYONS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Caterwaul Canyons"),
                8.0,
            ),
            link(
                "MIRAGE_ISTANBOA",
                "MIRAGE_EEREM_PALACE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Eerem Palace"),
                8.0,
            ),
            link(
                "MIRAGE_EEREM_PALACE",
                "MIRAGE_ZRUVAN_GROTTO",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Zruvan Grotto"),
                8.0,
            ),
            link(
                "MIRAGE_CARAVAN",
                "CHRONOVERGE",
                ZoneTransitionKind::WalkGate,
                Some((520.0, -390.0, 0.0)),
                None,
                9.0,
            ),
            link(
                "EMPYREA_AERIAL_SHORES",
                "EMPYREA_AERIEL_JUNGLE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Aeriel Jungle"),
                7.0,
            ),
            link(
                "EMPYREA_AERIEL_JUNGLE",
                "EMPYREA_ZANADU",
                ZoneTransitionKind::TransportNpc,
                None,
                Some("Zanadu"),
                7.0,
            ),
            link(
                "EMPYREA_ZANADU",
                "EMPYREA_OUTER_ATHANOR",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Outer Athanor"),
                7.0,
            ),
            link(
                "EMPYREA_OUTER_ATHANOR",
                "EMPYREA_INNER_ATHANOR",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Inner Athanor"),
                8.0,
            ),
            link(
                "EMPYREA_ZANADU",
                "EMPYREA_CHAOS_JUNGLE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Chaos Jungle"),
                7.0,
            ),
            link(
                "EMPYREA_CHAOS_JUNGLE",
                "EMPYREA_SEPIDIOUS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Sepidious"),
                8.0,
            ),
            link(
                "EMPYREA_ZANADU",
                "EMPYREA_SW_AERO_PLAINS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Southwest Aero Plains"),
                7.0,
            ),
            link(
                "EMPYREA_ZANADU",
                "EMPYREA_NE_AERO_PLAINS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Northeast Aero Plains"),
                7.0,
            ),
            link(
                "EMPYREA_SW_AERO_PLAINS",
                "EMPYREA_SAMSARA_VILLAGE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Samsara Village"),
                8.0,
            ),
            link(
                "EMPYREA_NE_AERO_PLAINS",
                "EMPYREA_VELO_CITY",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Velo City"),
                8.0,
            ),
            link(
                "EMPYREA_VELO_CITY",
                "EMPYREA_NEXUS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Nexus"),
                8.0,
            ),
            link(
                "EMPYREA_NEXUS",
                "EMPYREA_NIMBUS_CITADEL",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Nimbus Citadel"),
                8.0,
            ),
            link(
                "EMPYREA_AERIAL_SHORES",
                "HUSK",
                ZoneTransitionKind::TransportNpc,
                Some((310.0, 440.0, 20.0)),
                Some("Whirlyburly"),
                9.0,
            ),
            link(
                "KARAMELLE_CITY",
                "GUTENSTADT",
                ZoneTransitionKind::WalkGate,
                Some((-440.0, 510.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "LEMURIA_TELOS",
                "HALL_OF_HEROES",
                ZoneTransitionKind::WalkGate,
                Some((0.0, 560.0, 15.0)),
                None,
                8.0,
            ),
            link(
                "NOVUS_CONATUS",
                "ATAVISTIC_PLATEAU",
                ZoneTransitionKind::WalkGate,
                Some((390.0, 470.0, 0.0)),
                None,
                8.0,
            ),
            link(
                "WALLARU_HOPE_SPRINGS",
                "DREAMING_NIGHTMARE",
                ZoneTransitionKind::WalkGate,
                Some((-350.0, 610.0, 0.0)),
                Some("The Dreaming"),
                8.0,
            ),
            // Complete Arc 2 (Celestia, Zafaria, Avalon, Azteca, Khrysalis) links
            link(
                "CELESTIA_BASE_CAMP",
                "CELESTIA_SURVEY_CAMP",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Celestia Survey Camp"),
                8.0,
            ),
            link(
                "CELESTIA_SURVEY_CAMP",
                "CELESTIA_DISTRICT_OF_THE_STARS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("District of the Stars"),
                8.0,
            ),
            link(
                "CELESTIA_DISTRICT_OF_THE_STARS",
                "CELESTIA_GROTTO",
                ZoneTransitionKind::WalkGate,
                None,
                Some("The Grotto"),
                8.0,
            ),
            link(
                "CELESTIA_DISTRICT_OF_THE_STARS",
                "CELESTIA_STORMRIVEN",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Stormriven"),
                8.0,
            ),
            link(
                "CELESTIA_STORMRIVEN",
                "CELESTIA_SCIENCE_CENTER",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Science Center"),
                8.0,
            ),
            link(
                "CELESTIA_SCIENCE_CENTER",
                "CELESTIA_CRUSTACEAN_EMPIRE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Crustacean Empire"),
                8.0,
            ),
            link(
                "CELESTIA_CRUSTACEAN_EMPIRE",
                "CELESTIA_STELLARIUM",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Stellarium"),
                8.0,
            ),
            link(
                "CELESTIA_STELLARIUM",
                "CELESTIA_TRIAL_OF_THE_SPHERES",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Trial of the Spheres"),
                8.0,
            ),
            link(
                "ZAFARIA_BAOBAB",
                "ZAFARIA_SAVANNAH",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Savannah"),
                8.0,
            ),
            link(
                "ZAFARIA_SAVANNAH",
                "ZAFARIA_WATERFRONT",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Waterfront"),
                8.0,
            ),
            link(
                "ZAFARIA_WATERFRONT",
                "ZAFARIA_STONE_TOWN",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Stone Town"),
                8.0,
            ),
            link(
                "ZAFARIA_STONE_TOWN",
                "ZAFARIA_ZAMUNDA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Zamunda"),
                8.0,
            ),
            link(
                "ZAFARIA_ZAMUNDA",
                "ZAFARIA_DRUM_JUNGLE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Drum Jungle"),
                8.0,
            ),
            link(
                "ZAFARIA_DRUM_JUNGLE",
                "ZAFARIA_ELEPHANT_GRAVEYARD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Elephant Graveyard"),
                8.0,
            ),
            link(
                "ZAFARIA_ELEPHANT_GRAVEYARD",
                "MIRROR_LAKE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Mirror Lake"),
                8.0,
            ),
            link(
                "AVALON_CALIBURN",
                "AVALON_HIGH_ROAD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("High Road"),
                8.0,
            ),
            link(
                "AVALON_HIGH_ROAD",
                "AVALON_ABBEY_ROAD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Abbey Road"),
                8.0,
            ),
            link(
                "AVALON_ABBEY_ROAD",
                "AVALON_THE_WILD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("The Wild"),
                8.0,
            ),
            link(
                "AVALON_THE_WILD",
                "AVALON_THE_WYRD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("The Wyrd"),
                8.0,
            ),
            link(
                "AVALON_THE_WYRD",
                "AVALON_DUN_DARA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Dun Dara"),
                8.0,
            ),
            link(
                "AVALON_DUN_DARA",
                "AVALON_LAKE_SHORE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Lake Shore"),
                8.0,
            ),
            link(
                "AVALON_LAKE_SHORE",
                "AVALON_OUTER_YARD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Outer Yard"),
                8.0,
            ),
            link(
                "AVALON_OUTER_YARD",
                "AVALON_KEEP_OF_GANELON",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Keep of Ganelon"),
                8.0,
            ),
            link(
                "AZTECA_ZOCALO",
                "AZTECA_THREE_POINTS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Three Points"),
                8.0,
            ),
            link(
                "AZTECA_THREE_POINTS",
                "AZTECA_CENOTE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Cenote"),
                8.0,
            ),
            link(
                "AZTECA_CENOTE",
                "AZTECA_MANGROVE_MARSH",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Mangrove Marsh"),
                8.0,
            ),
            link(
                "AZTECA_MANGROVE_MARSH",
                "AZTECA_SALTMEADOW_SWAMP",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Saltmeadow Swamp"),
                8.0,
            ),
            link(
                "AZTECA_SALTMEADOW_SWAMP",
                "AZTECA_TIERRA_DE_BREA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Tierra de Brea"),
                8.0,
            ),
            link(
                "AZTECA_TIERRA_DE_BREA",
                "AZTECA_CLOUDBURST_FOREST",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Cloudburst Forest"),
                8.0,
            ),
            link(
                "AZTECA_CLOUDBURST_FOREST",
                "AZTECA_TWIN_GIANTS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Twin Giants"),
                8.0,
            ),
            link(
                "AZTECA_TWIN_GIANTS",
                "AZTECA_PITCH_BLACK_LAKE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Pitch Black Lake"),
                8.0,
            ),
            link(
                "AZTECA_PITCH_BLACK_LAKE",
                "AZTECA_FLOATING_MOUNTAINS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Floating Mountains"),
                8.0,
            ),
            link(
                "AZTECA_FLOATING_MOUNTAINS",
                "AZTECA_XIBALBA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Xibalba"),
                8.0,
            ),
            link(
                "KHRYSALIS_BASTION",
                "KHRYSALIS_SILENT_MARKET",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Silent Market"),
                8.0,
            ),
            link(
                "KHRYSALIS_SILENT_MARKET",
                "KHRYSALIS_LAST_WOOD",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Last Wood"),
                8.0,
            ),
            link(
                "KHRYSALIS_LAST_WOOD",
                "KHRYSALIS_FORT_RACHIAS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Fort Rachias"),
                8.0,
            ),
            link(
                "KHRYSALIS_FORT_RACHIAS",
                "KHRYSALIS_SARDONYX",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Sardonyx"),
                8.0,
            ),
            link(
                "KHRYSALIS_SARDONYX",
                "KHRYSALIS_THE_HIVE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("The Hive"),
                8.0,
            ),
            link(
                "KHRYSALIS_THE_HIVE",
                "KHRYSALIS_SHADOW_PALACE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Shadow Palace"),
                8.0,
            ),
            // Complete Arc 4 (Karamelle, Lemuria, Novus, Wallaru) links
            link(
                "KARAMELLE_CITY",
                "KARAMELLE_SWEETZBURG",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Sweetzburg"),
                8.0,
            ),
            link(
                "KARAMELLE_SWEETZBURG",
                "KARAMELLE_NIBELHEIM",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Nibelheim"),
                8.0,
            ),
            link(
                "KARAMELLE_NIBELHEIM",
                "KARAMELLE_BLACK_LICORICE_FOREST",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Black Licorice Forest"),
                8.0,
            ),
            link(
                "KARAMELLE_BLACK_LICORICE_FOREST",
                "KARAMELLE_GOBBLERTON",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Gobblerton"),
                8.0,
            ),
            link(
                "KARAMELLE_GOBBLERTON",
                "GUTENSTADT",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Gutenstadt"),
                8.0,
            ),
            link(
                "LEMURIA_TELOS",
                "LEMURIA_WILDLANDS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("The Wildlands"),
                8.0,
            ),
            link(
                "LEMURIA_WILDLANDS",
                "LEMURIA_MANDORIA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Mandoria"),
                8.0,
            ),
            link(
                "LEMURIA_MANDORIA",
                "LEMURIA_URSANIA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Ursania"),
                8.0,
            ),
            link(
                "LEMURIA_URSANIA",
                "LEMURIA_NIGHT_FOREST",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Night Forest"),
                8.0,
            ),
            link(
                "LEMURIA_NIGHT_FOREST",
                "LEMURIA_HEAP",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Heap"),
                8.0,
            ),
            link(
                "LEMURIA_HEAP",
                "HALL_OF_HEROES",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Hall of Heroes"),
                8.0,
            ),
            link(
                "NOVUS_CONATUS",
                "NOVUS_NEW_VICORGUA",
                ZoneTransitionKind::WalkGate,
                None,
                Some("New Vicorgua"),
                8.0,
            ),
            link(
                "NOVUS_NEW_VICORGUA",
                "NOVUS_STONE_OF_HEAVEN",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Stone of Heaven"),
                8.0,
            ),
            link(
                "NOVUS_STONE_OF_HEAVEN",
                "NOVUS_PUERTO_NUEVO",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Puerto Nuevo"),
                8.0,
            ),
            link(
                "NOVUS_PUERTO_NUEVO",
                "ATAVISTIC_PLATEAU",
                ZoneTransitionKind::WalkGate,
                None,
                Some("La Ville Rose"),
                8.0,
            ),
            link(
                "WALLARU_HOPE_SPRINGS",
                "WALLARU_EUCALYPTUS_HILLS",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Eucalyptus Hills"),
                8.0,
            ),
            link(
                "WALLARU_EUCALYPTUS_HILLS",
                "WALLARU_COLLIE_RANCH",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Collie Ranch"),
                8.0,
            ),
            link(
                "WALLARU_COLLIE_RANCH",
                "WALLARU_BILLABONG_RESORT",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Billabong Resort"),
                8.0,
            ),
            link(
                "WALLARU_BILLABONG_RESORT",
                "WALLARU_WARINGA_ISLAND",
                ZoneTransitionKind::WalkGate,
                None,
                Some("Waringa Island"),
                8.0,
            ),
            link(
                "WALLARU_WARINGA_ISLAND",
                "DREAMING_NIGHTMARE",
                ZoneTransitionKind::WalkGate,
                None,
                Some("The Dreaming"),
                8.0,
            ),
        ];

        // Spiral Door World Gate connections across Arc 1 - Arc 4 Worlds
        for world_hub in [
            "KROKOTOPIA_OASIS",
            "MARLEYBONE_REGENT_SQUARE",
            "MOOSHU_JADE_PALACE",
            "DRAGONSPYRE_BASILICA",
            "GRIZZLEHEIM_NORTHGUARD",
            "CELESTIA_BASE_CAMP",
            "ZAFARIA_BAOBAB",
            "AVALON_CALIBURN",
            "AZTECA_ZOCALO",
            "KHRYSALIS_BASTION",
            "ARCANUM",
            "POLARIS_WALRUSKBERG",
            "MIRAGE_CARAVAN",
            "EMPYREA_AERIAL_SHORES",
            "KARAMELLE_CITY",
            "LEMURIA_TELOS",
            "NOVUS_CONATUS",
            "WALLARU_HOPE_SPRINGS",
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

        // Arcanum World Gate fast-hub links to Arc 3 & Arc 4 Worlds
        for endgame_hub in [
            "POLARIS_WALRUSKBERG",
            "MIRAGE_CARAVAN",
            "EMPYREA_AERIAL_SHORES",
            "KARAMELLE_CITY",
            "LEMURIA_TELOS",
            "NOVUS_CONATUS",
            "WALLARU_HOPE_SPRINGS",
        ] {
            links.push(link(
                "ARCANUM",
                endgame_hub,
                ZoneTransitionKind::WorldGateSpiralDoor,
                Some((0.0, -320.0, 0.0)),
                Some("World Gate"),
                7.0,
            ));
        }

        let anchors = vec![
            // Arc 3 & Arc 4 Endgame Trainers & Farming Sigils
            PackSpatialAnchor {
                anchor_id: "trainer.velma_shadow".to_string(),
                name: "Velma von Venkman".to_string(),
                aliases: vec![
                    "Shadow Magic Trainer".to_string(),
                    "Shadow Shrike".to_string(),
                ],
                zone: "ARCANUM".to_string(),
                x: 210.0,
                y: 195.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Velma von Venkman".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "trainer.ignus_ferric".to_string(),
                name: "Ignus Ferric".to_string(),
                aliases: vec![
                    "Arcanum Crafting".to_string(),
                    "Revered Crafting".to_string(),
                ],
                zone: "ARCANUM".to_string(),
                x: -240.0,
                y: -110.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Ignus Ferric".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.abandoned_house".to_string(),
                name: "Abandoned House".to_string(),
                aliases: vec![
                    "King Detritus".to_string(),
                    "FarmDragoonGearLv130".to_string(),
                    "The Devourer".to_string(),
                ],
                zone: "CATACOMBS".to_string(),
                x: 145.0,
                y: 380.0,
                z: -10.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Abandoned House".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.warden_vissarovich".to_string(),
                name: "The Basstille Cell Block A".to_string(),
                aliases: vec![
                    "Warden Vissarovich".to_string(),
                    "Assistant Warden Porfiry".to_string(),
                ],
                zone: "POLARIS_THE_BASSTILLE".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Cell Block A".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.ivan_frigid_maw".to_string(),
                name: "Frigid Mine Docks".to_string(),
                aliases: vec!["Ivan".to_string(), "Pit Boss Minak".to_string()],
                zone: "POLARIS_FRIGID_MAW".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Frigid Mine Docks".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.omen_stribog".to_string(),
                name: "Omen's Hideout".to_string(),
                aliases: vec!["Omen Stribog".to_string()],
                zone: "POLARIS_RIVER_OF_FROZEN_TEARS".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Omen's Hideout".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.tajniak".to_string(),
                name: "Sunless Shrine".to_string(),
                aliases: vec!["Tajniak".to_string(), "Jawniak".to_string()],
                zone: "POLARIS_RIVER_OF_FROZEN_TEARS".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Sunless Shrine".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.baba_yaga".to_string(),
                name: "Statue Garden".to_string(),
                aliases: vec!["Baba Yaga".to_string()],
                zone: "POLARIS_FORLORN_TAYG".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Statue Garden".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.ygor_titan_forge".to_string(),
                name: "Titan Forge".to_string(),
                aliases: vec!["Ygor".to_string()],
                zone: "POLARIS_KATABA_ICEBLOCK".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Titan Forge".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.ludus_beastmaster".to_string(),
                name: "The Kennels".to_string(),
                aliases: vec![
                    "Ludus the Beastmaster".to_string(),
                    "Colonel Ivanenko".to_string(),
                ],
                zone: "POLARIS_URVILLE_STATION".to_string(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("The Kennels".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Candidate,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.the_rat".to_string(),
                name: "The Rat".to_string(),
                aliases: vec![
                    "Rasputin".to_string(),
                    "Titan's Jaw".to_string(),
                    "Horizon Hold".to_string(),
                ],
                zone: "TITANS_JAW".to_string(),
                x: 0.0,
                y: 520.0,
                z: 30.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Rasputin".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.chronoverge".to_string(),
                name: "The Chronoverge".to_string(),
                aliases: vec!["Grandfather Spider".to_string()],
                zone: "CHRONOVERGE".to_string(),
                x: 0.0,
                y: 610.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Chronoverge".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.storm_titan".to_string(),
                name: "Storm Titan".to_string(),
                aliases: vec!["Trident".to_string(), "Medulla".to_string()],
                zone: "HUSK".to_string(),
                x: 80.0,
                y: 690.0,
                z: 45.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Storm Titan".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.aberrant_paradox".to_string(),
                name: "Aberrant Paradox".to_string(),
                aliases: vec!["Karamelle Finale".to_string()],
                zone: "GUTENSTADT".to_string(),
                x: -120.0,
                y: 470.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Aberrant Paradox".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.hall_of_heroes".to_string(),
                name: "Hall of Heroes".to_string(),
                aliases: vec![
                    "FarmMercilessGearLv150".to_string(),
                    "Lemuria Finale".to_string(),
                ],
                zone: "HALL_OF_HEROES".to_string(),
                x: 0.0,
                y: 540.0,
                z: 20.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Hall of Heroes".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.aeon_of_atavus".to_string(),
                name: "Aeon of Atavus".to_string(),
                aliases: vec!["FarmAeonGearLv160".to_string(), "Atavus".to_string()],
                zone: "ATAVISTIC_PLATEAU".to_string(),
                x: 210.0,
                y: 630.0,
                z: 10.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Aeon of Atavus".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.nightmare".to_string(),
                name: "Nightmare".to_string(),
                aliases: vec![
                    "FarmReaverGearLv170".to_string(),
                    "Malus".to_string(),
                    "Freddie Kroaker".to_string(),
                ],
                zone: "DREAMING_NIGHTMARE".to_string(),
                x: -90.0,
                y: 580.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Nightmare".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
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
            // Expanded Arc 1 - Arc 3 Sigils & Trainers
            PackSpatialAnchor {
                anchor_id: "sigil.sunken_city".to_string(),
                name: "Sunken CityGrubb".replace("CityGrubb", "City"),
                aliases: vec!["Grubb".to_string()],
                zone: "SUNKEN_CITY".to_string(),
                x: 410.0,
                y: -520.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Sunken City".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.waterworks".to_string(),
                name: "Waterworks".to_string(),
                aliases: vec![
                    "FarmWaterworksGearLv60".to_string(),
                    "Luska Charmbeak".to_string(),
                    "Sylster Glowstorm".to_string(),
                ],
                zone: "CRAB_ALLEY".to_string(),
                x: 290.0,
                y: -440.0,
                z: -20.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Waterworks".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "trainer.niles_balance_tree".to_string(),
                name: "Niles".to_string(),
                aliases: vec![
                    "Balance Tree".to_string(),
                    "Elemental Blade".to_string(),
                    "Spirit Blade".to_string(),
                ],
                zone: "KROKOSPHINX".to_string(),
                x: -140.0,
                y: 230.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Niles".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.loremaster".to_string(),
                name: "Loremaster".to_string(),
                aliases: vec!["Loremaster Chamber".to_string()],
                zone: "THE_ATHENAEUM".to_string(),
                x: -85.0,
                y: 340.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Loremaster".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.malistaire_drake".to_string(),
                name: "Great Spyre".to_string(),
                aliases: vec!["Malistaire Drake".to_string()],
                zone: "CROWN_OF_FIRE".to_string(),
                x: 0.0,
                y: 680.0,
                z: 40.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Great Spyre".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.halfang_bristlecrown".to_string(),
                name: "Halfang Bristlecrown".to_string(),
                aliases: vec!["Vestrilund Cave".to_string()],
                zone: "WINTERTUSK_SUDRILUND".to_string(),
                x: -320.0,
                y: 410.0,
                z: 15.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Halfang".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "trainer.celestia_sun".to_string(),
                name: "Leland Burl".to_string(),
                aliases: vec![
                    "TrainGargantuanLv50".to_string(),
                    "Sun School Trainer".to_string(),
                ],
                zone: "CELESTIA_BASE_CAMP".to_string(),
                x: 190.0,
                y: -260.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Sun School".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "trainer.zafaria_sun_obelisk".to_string(),
                name: "Drum Jungle Sun Obelisk".to_string(),
                aliases: vec!["TrainColossalLv64".to_string()],
                zone: "ZAFARIA_BAOBAB".to_string(),
                x: 340.0,
                y: -190.0,
                z: 0.0,
                is_npc: true,
                is_sigil: false,
                required_prompt: Some("Sun Obelisk".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.mirror_lake".to_string(),
                name: "Mirror Lake".to_string(),
                aliases: vec!["Pixie Stix".to_string()],
                zone: "MIRROR_LAKE".to_string(),
                x: 0.0,
                y: 410.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Mirror Lake".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.tartarus".to_string(),
                name: "Tartarus".to_string(),
                aliases: vec!["Cronus".to_string(), "Hades the Unseen".to_string()],
                zone: "TARTARUS".to_string(),
                x: 120.0,
                y: 540.0,
                z: -20.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Tartarus".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "sigil.castle_darkmoor".to_string(),
                name: "Castle Darkmoor".to_string(),
                aliases: vec![
                    "FarmDarkmoorGearLv100".to_string(),
                    "Malistaire the Undying".to_string(),
                    "Shane von Shane".to_string(),
                ],
                zone: "DARKMOOR".to_string(),
                x: 0.0,
                y: 490.0,
                z: 0.0,
                is_npc: false,
                is_sigil: true,
                required_prompt: Some("Castle Darkmoor".to_string()),
                corridor_waypoints: Vec::new(),
                sidewalk_waypoints: Vec::new(),
                evidence_grade: CorridorGrade::Repeatable,
            },
            PackSpatialAnchor {
                anchor_id: "kiosk.pet_dance".to_string(),
                name: "Dance Game Kiosk".to_string(),
                aliases: vec!["Pet Dance".to_string()],
                zone: "PET_PAVILION".to_string(),
                x: -60.0,
                y: 210.0,
                z: 0.0,
                is_npc: false,
                is_sigil: false,
                required_prompt: Some("Dance Game".to_string()),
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

    /// Resolves any known zone ID, internal path, display name, or `WizardCity_<Zone>` token
    /// strictly against `self.zones`. Returns `None` for empty or unrecognised zone names (never
    /// falling back to `"COMMONS"`; audit E-012 / P-16).
    pub fn resolve_known_zone(&self, raw: &str) -> Option<&str> {
        let needle = norm_token(raw);
        if needle.is_empty() {
            return None;
        }
        let stripped_wc = raw
            .trim()
            .strip_prefix("WizardCity_")
            .or_else(|| raw.trim().strip_prefix("wizardcity_"))
            .map(norm_token)
            .filter(|s| !s.is_empty());

        for z in &self.zones {
            let matches_token = |tok: &str| {
                norm_token(&z.zone_id) == tok
                    || norm_token(&z.display_name) == tok
                    || z.aliases.iter().any(|al| norm_token(al) == tok)
            };
            if matches_token(&needle) || stripped_wc.as_deref().is_some_and(matches_token) {
                return Some(z.zone_id.as_str());
            }
        }
        None
    }

    /// Computes the exact minimum unweighted gate-hop count between two known zones in `self.links`
    /// via BFS. Returns `None` if either zone is unknown or no directed/bidirectional path exists
    /// in this topology pack (P-16).
    pub fn hop_distance_between(&self, from_zone: &str, to_zone: &str) -> Option<usize> {
        let start = self.resolve_known_zone(from_zone)?;
        let goal = self.resolve_known_zone(to_zone)?;
        if start == goal {
            return Some(0);
        }

        let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for l in &self.links {
            let (Some(u), Some(v)) = (
                self.resolve_known_zone(&l.from_zone),
                self.resolve_known_zone(&l.to_zone),
            ) else {
                continue;
            };
            adj.entry(u).or_default().push(v);
            if l.bidirectional {
                adj.entry(v).or_default().push(u);
            }
        }

        let mut visited: BTreeSet<&str> = BTreeSet::new();
        let mut queue: VecDeque<(&str, usize)> = VecDeque::new();
        visited.insert(start);
        queue.push_back((start, 0));

        while let Some((cur, dist)) = queue.pop_front() {
            if let Some(neighbors) = adj.get(cur) {
                for &next in neighbors {
                    if next == goal {
                        return Some(dist + 1);
                    }
                    if visited.insert(next) {
                        queue.push_back((next, dist + 1));
                    }
                }
            }
        }
        None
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
