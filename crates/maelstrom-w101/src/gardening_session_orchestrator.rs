//! `gardening_session_orchestrator`: Autonomous gardening energy allocation, pest curing,
//! need satisfaction, and crop harvest lifecycle engine.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Plant Need & Pest State Machine:
//!    Models complete plant lifecycle stages (`Seed`, `Seedling`, `Young`, `Mature`, `Elder`, `Wilting`, `Dead`),
//!    five canonical plant needs (`Water`, `Sunlight`, `Pollination`, `Music`, `Magic`), and pests (Rank 1..6,
//!    with Rank 7 Pixie preserved as a growth-accelerating "Like").
//! 2. Energy Budgeting & AoE Clustering:
//!    - Evaluates available character energy against a safety reserve (`min_energy_reserve`, default: 10)
//!      to prevent stranding Pet Pavilion training or emergency potion runs.
//!    - Computes spatial clusters within AoE spell radius (15.0u for Medium, 25.0u for Large/69-plots) to
//!      maximize energy efficiency, triggering AoE spells whenever >= 3 plants share a need.
//! 3. Zero-Energy Harvest Priority:
//!    Prioritizes Elder and Mature harvests ahead of energy-consuming spell casts since harvesting in
//!    Wizard101 consumes 0 energy, instantly freeing plots and replenishing mega snack and seed reserves.
//! 4. Crown Shop / Energy Elixir / Crown Revive Exclusion Guard:
//!    Per `AGENTS.md`: "Volume changes and Crown Shop purchases are excluded."
//!    Any UI prompt offering to purchase Energy Elixirs with Crowns ("Buy Energy Elixir for 250 Crowns"),
//!    revive dead plants with Crowns, or fast-forward maturity with Crowns triggers an immediate hard block,
//!    emits an emergency `VK_ESCAPE` (0x1B) dismiss pulse, and logs an audit latch.
//!
//! # Unsourced numbers (GARDEN-DATA-RECONCILE-01)
//! None of the game numbers in this module has a recorded source: the spell energy costs
//! (2/5/15/25), AoE radii (15.0u/25.0u), the `>= 3 plants` AoE trigger, the Rank 7 Pixie pest
//! rank, the `min_energy_reserve` default of 10 and the 0-energy harvest are hypotheses, not
//! qualified facts. The only sourced gardening values are the legacy growth hours and like boosts
//! in `ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json`. Treat outputs of this planner
//! as drafts until a recorded session (task part B) qualifies these values.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry,
};

/// The `w101.gardening.session` capability: advance the gardening session by one step.
pub struct GardenStep;

/// The arguments of [`GardeningSessionOrchestrator::step`].
pub struct GardenStepRequest<'a> {
    pub now_ms: f64,
    pub current_energy: u32,
    pub prompt_text: Option<&'a str>,
    pub supervisor: &'a DispatchSupervisor,
    pub verified: bool,
}

impl Capability for GardenStep {
    const ID: &'static str = "w101.gardening.session";
    type Request<'a> = GardenStepRequest<'a>;
    type Response = GardeningStepReceipt;
}

impl CapabilityProviderMut<GardenStep> for GardeningSessionOrchestrator {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: GardenStepRequest<'_>) -> GardeningStepReceipt {
        self.step(
            r.now_ms,
            r.current_energy,
            r.prompt_text,
            r.supervisor,
            r.verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "w101.gardening.session",
        inputs: &["energy", "prompt-text", "supervisor"],
        outputs: &["input-events"],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use crate::bazaar_and_crafting_orchestrator::{
    BazaarPolicy, CrafterRank, CraftingRecipe, CraftingStationKind, RecipeIngredient,
};
use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

/// Plant growth-stage timings, like boosts and cast order from the legacy gardening bot's
/// configuration, kept equal to `ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json` by
/// `tests/catalog_provenance_tests.rs`. These are the teacher's settings, not qualified facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyPlantFact {
    pub name: String,
    pub seedling_hours: f64,
    pub young_hours: f64,
    pub mature_hours: f64,
    pub likes: BTreeMap<String, f64>,
    pub legacy_care_order: Vec<String>,
    /// Explicit qualification status for fields not yet measured in a live session.
    pub need_to_spell_status: String,
}

/// Externalized domain catalog for Wizard101 gardening and Bazaar/crafting policies.
///
/// Exported to `games/w101/gardening_and_bazaar_catalog.json`, served dynamically by
/// `MaelstromDataServer`, and cryptographically pinned inside `w101.mpck`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardeningAndBazaarCatalogPack {
    pub schema_version: u32,
    pub gardening_policy: GardeningPolicy,
    pub bazaar_policy: BazaarPolicy,
    /// Read from older exports under the misleading name `qualified_plant_facts`.
    #[serde(alias = "qualified_plant_facts")]
    pub legacy_plant_facts: Vec<LegacyPlantFact>,
    pub default_spells: Vec<GardeningSpell>,
    pub default_recipes: Vec<CraftingRecipe>,
    /// Where each field comes from (see `crate::catalog_provenance`).
    #[serde(default)]
    pub provenance: crate::catalog_provenance::CatalogProvenance,
}

impl GardeningAndBazaarCatalogPack {
    /// Builds the canonical Wizard101 gardening & Bazaar/crafting catalog.
    pub fn w101_default() -> Self {
        let mut likes = BTreeMap::new();
        likes.insert("tropical_garden_gnome".to_string(), 0.25);
        likes.insert("pixie".to_string(), 0.20);
        likes.insert("sandwich_station".to_string(), 0.20);
        likes.insert("red_barn_farm".to_string(), 0.15);
        likes.insert("litter".to_string(), 0.10);
        likes.insert("king_parsley".to_string(), 0.10);

        Self {
            schema_version: 1,
            gardening_policy: GardeningPolicy::default(),
            bazaar_policy: BazaarPolicy::default(),
            legacy_plant_facts: vec![LegacyPlantFact {
                name: "Couch Potatoes".to_string(),
                seedling_hours: 13.0,
                young_hours: 29.0,
                mature_hours: 216.0,
                likes,
                legacy_care_order: vec![
                    "Downpour".to_string(),
                    "Flute Ensemble".to_string(),
                    "Gusty Winds".to_string(),
                ],
                need_to_spell_status: "unknown".to_string(),
            }],
            default_spells: GardeningSessionOrchestrator::default_spells(),
            default_recipes: vec![
                CraftingRecipe {
                    recipe_id: "transmute_diamond".to_string(),
                    name: "Transmute Diamond".to_string(),
                    output_item: "Diamond".to_string(),
                    output_quantity: 1,
                    station_required: CraftingStationKind::Card,
                    rank_required: CrafterRank::Novice,
                    reagents: vec![RecipeIngredient {
                        name: "Ore".to_string(),
                        quantity: 15,
                    }],
                    treasure_cards: Vec::new(),
                    cooldown_duration_ms: 0.0,
                    is_transmute: true,
                },
                CraftingRecipe {
                    recipe_id: "transmute_black_pearl".to_string(),
                    name: "Transmute Black Pearl".to_string(),
                    output_item: "Black Pearl".to_string(),
                    output_quantity: 1,
                    station_required: CraftingStationKind::Card,
                    rank_required: CrafterRank::Initiate,
                    reagents: vec![RecipeIngredient {
                        name: "Black Lotus".to_string(),
                        quantity: 15,
                    }],
                    treasure_cards: Vec::new(),
                    cooldown_duration_ms: 0.0,
                    is_transmute: true,
                },
                CraftingRecipe {
                    recipe_id: "transmute_sunstone".to_string(),
                    name: "Transmute Sunstone".to_string(),
                    output_item: "Sunstone".to_string(),
                    output_quantity: 1,
                    station_required: CraftingStationKind::Card,
                    rank_required: CrafterRank::Adept,
                    reagents: vec![RecipeIngredient {
                        name: "Sandstone".to_string(),
                        quantity: 15,
                    }],
                    treasure_cards: Vec::new(),
                    cooldown_duration_ms: 0.0,
                    is_transmute: true,
                },
            ],
            provenance: crate::catalog_provenance::CatalogProvenance::unverified()
                .source(
                    "legacy-gardening-bot",
                    "gardening-bot-main.zip (SHA-256 ff395a786a86419614ac2c8f34ee322eefd6b4cdae9483a8bca2544cd904937a)                      config/plant_info.json and config/orderings.json; mirrored with per-value                      sources in ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json",
                )
                .field("gardening_policy", crate::catalog_provenance::MAELSTROM_POLICY)
                .field("bazaar_policy", crate::catalog_provenance::MAELSTROM_POLICY)
                .field("legacy_plant_facts", "legacy-gardening-bot")
                .field("default_spells", crate::catalog_provenance::UNSOURCED)
                .field("default_recipes", crate::catalog_provenance::UNSOURCED),
        }
    }
}

/// Plant lifecycle stages in Wizard101 gardening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlantGrowthStage {
    /// Newly planted seed; germinating into a seedling.
    Seed,
    /// Sprouting seedling; incapable of developing pests or needs.
    Seedling,
    /// Actively growing vegetative phase; can develop needs and pests.
    Young,
    /// Mature flowering plant; periodic harvests available (reagents, gold, snacks).
    Mature,
    /// Terminal Elder stage; final harvest yields mega snacks, seeds, and rare reagents.
    Elder,
    /// Neglected plant with unsatisfied needs; growth frozen until revived.
    Wilting,
    /// Terminal dead plant; requires Revive spell or plowing.
    Dead,
}

/// The five canonical plant needs in Wizard101.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlantNeed {
    Water = 1 << 0,
    Sunlight = 1 << 1,
    Pollination = 1 << 2,
    Music = 1 << 3,
    Magic = 1 << 4,
}

impl PlantNeed {
    pub const ALL: [PlantNeed; 5] = [
        PlantNeed::Water,
        PlantNeed::Sunlight,
        PlantNeed::Pollination,
        PlantNeed::Music,
        PlantNeed::Magic,
    ];

    pub const fn bitmask(&self) -> u8 {
        *self as u8
    }
}

/// Pest rank classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PestRank {
    None = 0,
    Rank1 = 1,
    Rank2 = 2,
    Rank3 = 3,
    Rank4 = 4,
    Rank5 = 5,
    Rank6 = 6,
    /// Beneficial fairy aura; accelerates plant growth and must NEVER be cured or dispelled.
    Pixie = 7,
}

impl PestRank {
    pub fn from_u8(val: u8) -> Self {
        match val {
            1 => PestRank::Rank1,
            2 => PestRank::Rank2,
            3 => PestRank::Rank3,
            4 => PestRank::Rank4,
            5 => PestRank::Rank5,
            6 => PestRank::Rank6,
            7 => PestRank::Pixie,
            _ => PestRank::None,
        }
    }

    pub fn is_harmful(&self) -> bool {
        matches!(
            self,
            PestRank::Rank1
                | PestRank::Rank2
                | PestRank::Rank3
                | PestRank::Rank4
                | PestRank::Rank5
                | PestRank::Rank6
        )
    }
}

/// An individual garden plant instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardenPlant {
    pub plant_id: u64,
    pub name: String,
    pub stage: PlantGrowthStage,
    pub position: (f64, f64, f64),
    pub needs_bitmask: u8,
    pub pest_rank: PestRank,
    pub growth_progress: f64, // 0.0 to 1.0
}

impl GardenPlant {
    pub fn new(plant_id: u64, name: impl Into<String>, position: (f64, f64, f64)) -> Self {
        Self {
            plant_id,
            name: name.into(),
            stage: PlantGrowthStage::Young,
            position,
            needs_bitmask: 0,
            pest_rank: PestRank::None,
            growth_progress: 0.0,
        }
    }

    pub fn has_need(&self, need: PlantNeed) -> bool {
        (self.needs_bitmask & need.bitmask()) != 0
    }

    pub fn add_need(&mut self, need: PlantNeed) {
        self.needs_bitmask |= need.bitmask();
    }

    pub fn clear_need(&mut self, need: PlantNeed) {
        self.needs_bitmask &= !need.bitmask();
    }

    pub fn has_harmful_pest(&self) -> bool {
        self.pest_rank.is_harmful()
    }

    pub fn is_ready_for_harvest(&self) -> bool {
        self.stage == PlantGrowthStage::Mature || self.stage == PlantGrowthStage::Elder
    }
}

/// Specification for a gardening utility or cantrip spell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardeningSpell {
    pub spell_id: String,
    pub name: String,
    pub energy_cost: u32,
    pub target_need: Option<PlantNeed>,
    pub pest_rank_cleared: Option<u8>,
    pub aoe_radius: f64,
    pub is_harvest: bool,
    pub is_revive: bool,
}

impl GardeningSpell {
    pub fn is_aoe(&self) -> bool {
        self.aoe_radius > 0.0
    }
}

/// Policy governing autonomous gardening priority and energy preservation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardeningPolicy {
    /// Minimum energy to preserve for pet training or emergency recovery (default: 10).
    pub min_energy_reserve: u32,
    /// Minimum plant cluster count to justify casting an AoE spell instead of single-target (default: 3).
    pub prefer_aoe_threshold: usize,
    /// Automatically harvest mature plants for periodic rewards (default: true).
    pub auto_harvest_mature: bool,
    /// Automatically harvest elder plants for mega snacks and seed return (default: true).
    pub auto_harvest_elder: bool,
    /// Automatically dispatch pest eradication spells (default: true).
    pub auto_cure_pests: bool,
    /// Automatically satisfy environmental needs (Water, Sun, etc.) (default: true).
    pub auto_satisfy_needs: bool,
    /// Strictly preserve beneficial Pixies and reject spells that dispel them (default: true).
    pub preserve_pixies: bool,
}

/// W101's gardening and bazaar catalog, the pack file itself
/// (`games/w101/gardening_and_bazaar_catalog.json`): the one source of [`GardeningPolicy`] and
/// `BazaarPolicy` defaults, also mounted as `/policy/gardening` and `/policy/bazaar` tags for
/// the neutral `resource_band` rung program.
pub const PACK_GARDEN_BAZAAR_CATALOG: &str =
    include_str!("../../../games/w101/gardening_and_bazaar_catalog.json");

impl GardeningPolicy {
    /// The policy read from a catalog's `/gardening_policy`. Errors on a missing or ill-typed key.
    pub fn from_pack_policy(raw: &str) -> Result<Self, alloc::string::String> {
        let p = maelstrom_core::policy_tables::PackPolicy::parse(raw, "/gardening_policy")?;
        Ok(Self {
            min_energy_reserve: p.whole("min_energy_reserve")?,
            prefer_aoe_threshold: p.whole("prefer_aoe_threshold")? as usize,
            auto_harvest_mature: p.flag("auto_harvest_mature")?,
            auto_harvest_elder: p.flag("auto_harvest_elder")?,
            auto_cure_pests: p.flag("auto_cure_pests")?,
            auto_satisfy_needs: p.flag("auto_satisfy_needs")?,
            preserve_pixies: p.flag("preserve_pixies")?,
        })
    }

    /// A policy that spends nothing and automates nothing.
    fn idle() -> Self {
        Self {
            min_energy_reserve: u32::MAX,
            prefer_aoe_threshold: usize::MAX,
            auto_harvest_mature: false,
            auto_harvest_elder: false,
            auto_cure_pests: false,
            auto_satisfy_needs: false,
            preserve_pixies: true,
        }
    }
}

impl Default for GardeningPolicy {
    /// The W101 pack's policy; if the embedded file ever fails to parse, nothing is spent or
    /// automated rather than acting on guessed numbers.
    fn default() -> Self {
        Self::from_pack_policy(PACK_GARDEN_BAZAAR_CATALOG).unwrap_or_else(|_| Self::idle())
    }
}

/// Concrete action proposed by the gardening orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GardeningActionProposal {
    /// Cast an environmental need satisfaction spell.
    CastNeedSpell {
        spell_id: String,
        need: PlantNeed,
        target_center: (f64, f64, f64),
        energy_cost: u32,
        plants_affected: Vec<u64>,
    },
    /// Cast a pest eradication spell.
    CastPestSpell {
        spell_id: String,
        max_pest_rank: u8,
        target_center: (f64, f64, f64),
        energy_cost: u32,
        plants_affected: Vec<u64>,
    },
    /// Harvest a mature or elder plant (consumes 0 energy).
    HarvestPlant {
        plant_id: u64,
        is_elder: bool,
        target_pos: (f64, f64, f64),
    },
    /// Revive a wilting or dead plant.
    RevivePlant {
        plant_id: u64,
        energy_cost: u32,
        target_pos: (f64, f64, f64),
    },
    /// Energy reserve boundary reached; action gated until energy regenerates.
    EnergyExhaustedGated {
        energy_available: u32,
        energy_needed: u32,
    },
    /// All plots are fully satisfied, healthy, and harvested.
    AllPlotsSatisfied,
    /// UI prompt offered a Crown speedup or Crown energy elixir; strictly prohibited.
    CrownSpeedupBlocked,
}

/// High-level operational phase for the gardening orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GardeningSessionPhase {
    /// Inactive; awaiting command or entering garden zone.
    Inactive,
    /// Inspecting plot statuses, plant stages, and environmental needs.
    InspectingGarden,
    /// Harvesting mature or elder crops (0 energy).
    HarvestingCrops,
    /// Casting pest eradication spells.
    CuringPests,
    /// Casting hydration and environmental need spells.
    SatisfyingNeeds,
    /// Energy depleted below safety threshold.
    EnergyDepleted,
    /// Garden maintenance cycle completed.
    Completed,
}

/// Historical telemetry and performance statistics for gardening.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GardeningStats {
    pub total_mature_harvests: u32,
    pub total_elder_harvests: u32,
    pub total_needs_satisfied: u32,
    pub total_pests_cured: u32,
    pub total_plants_revived: u32,
    pub total_energy_spent: u32,
    pub total_crown_speedups_blocked: u32,
}

/// Step receipt returned on each gardening cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct GardeningStepReceipt {
    pub phase: GardeningSessionPhase,
    pub events: Vec<InputEvent>,
    pub action: Option<GardeningActionProposal>,
    pub crown_blocked: bool,
}

/// Configuration settings for the Gardening Orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardeningConfig {
    pub policy: GardeningPolicy,
    pub interact_key_code: u32,
    pub cast_key_code: u32,
    pub dismiss_key_code: u32,
    pub action_debounce_ms: f64,
}

impl Default for GardeningConfig {
    fn default() -> Self {
        Self {
            policy: GardeningPolicy::default(),
            interact_key_code: 0x58, // VK_X
            cast_key_code: 0x20,     // VK_SPACE
            dismiss_key_code: 0x1B,  // VK_ESCAPE
            action_debounce_ms: 350.0,
        }
    }
}

/// Top-level Autonomous Gardening Session Orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardeningSessionOrchestrator {
    config: GardeningConfig,
    stats: GardeningStats,
    phase: GardeningSessionPhase,
    plants: BTreeMap<u64, GardenPlant>,
    known_spells: Vec<GardeningSpell>,
    last_action_time_ms: f64,
}

impl GardeningSessionOrchestrator {
    /// Constructs a new `GardeningSessionOrchestrator` loaded with standard canonical spells.
    pub fn new(config: GardeningConfig) -> Self {
        let mut orch = Self {
            config,
            stats: GardeningStats::default(),
            phase: GardeningSessionPhase::Inactive,
            plants: BTreeMap::new(),
            known_spells: Vec::new(),
            last_action_time_ms: -1_000.0,
        };
        orch.register_default_spells();
        orch
    }

    /// Constructs a `GardeningSessionOrchestrator` from an externalized
    /// [`GardeningAndBazaarCatalogPack`].
    pub fn from_catalog_pack(
        mut config: GardeningConfig,
        pack: &GardeningAndBazaarCatalogPack,
    ) -> Self {
        config.policy = pack.gardening_policy.clone();
        let mut orch = Self {
            config,
            stats: GardeningStats::default(),
            phase: GardeningSessionPhase::Inactive,
            plants: BTreeMap::new(),
            known_spells: Vec::new(),
            last_action_time_ms: -1_000.0,
        };
        for spell in &pack.default_spells {
            orch.register_spell(spell.clone());
        }
        orch
    }

    /// Accessors
    pub fn config(&self) -> &GardeningConfig {
        &self.config
    }

    pub fn stats(&self) -> &GardeningStats {
        &self.stats
    }

    pub fn phase(&self) -> GardeningSessionPhase {
        self.phase
    }

    pub fn plant_count(&self) -> usize {
        self.plants.len()
    }

    pub fn plant(&self, plant_id: u64) -> Option<&GardenPlant> {
        self.plants.get(&plant_id)
    }

    pub fn plant_mut(&mut self, plant_id: u64) -> Option<&mut GardenPlant> {
        self.plants.get_mut(&plant_id)
    }

    /// Adds or updates a plant entity in the garden bed.
    pub fn upsert_plant(&mut self, plant: GardenPlant) {
        self.plants.insert(plant.plant_id, plant);
    }

    /// Removes a plant from the garden bed (e.g. after Elder harvest).
    pub fn remove_plant(&mut self, plant_id: u64) -> Option<GardenPlant> {
        self.plants.remove(&plant_id)
    }

    /// Registers a known gardening spell.
    pub fn register_spell(&mut self, spell: GardeningSpell) {
        self.known_spells.retain(|s| s.spell_id != spell.spell_id);
        self.known_spells.push(spell);
    }

    /// Clears all registered plants from the garden bed.
    pub fn clear_plants(&mut self) {
        self.plants.clear();
    }

    /// Returns the default gardening spell table. Costs and radii below are unsourced
    /// hypotheses (see the module header), not measured game values.
    pub fn default_spells() -> Vec<GardeningSpell> {
        vec![
            // Need Spells: Single Target (2 energy)
            GardeningSpell {
                spell_id: "spell_douse".to_string(),
                name: "Douse".to_string(),
                energy_cost: 2,
                target_need: Some(PlantNeed::Water),
                pest_rank_cleared: None,
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_warmth".to_string(),
                name: "Warmth".to_string(),
                energy_cost: 2,
                target_need: Some(PlantNeed::Sunlight),
                pest_rank_cleared: None,
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_flute_solo".to_string(),
                name: "Flute Solo".to_string(),
                energy_cost: 2,
                target_need: Some(PlantNeed::Music),
                pest_rank_cleared: None,
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_bee_swarm".to_string(),
                name: "Bee Swarm".to_string(),
                energy_cost: 2,
                target_need: Some(PlantNeed::Pollination),
                pest_rank_cleared: None,
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_touch_magic".to_string(),
                name: "Touch of Magic".to_string(),
                energy_cost: 2,
                target_need: Some(PlantNeed::Magic),
                pest_rank_cleared: None,
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: false,
            },
            // Need Spells: Large AoE (15 energy, 25.0u radius)
            GardeningSpell {
                spell_id: "spell_rain_shower".to_string(),
                name: "Rain Shower".to_string(),
                energy_cost: 15,
                target_need: Some(PlantNeed::Water),
                pest_rank_cleared: None,
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_solar_flare".to_string(),
                name: "Solar Flare".to_string(),
                energy_cost: 15,
                target_need: Some(PlantNeed::Sunlight),
                pest_rank_cleared: None,
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_flute_symphony".to_string(),
                name: "Flute Symphony".to_string(),
                energy_cost: 15,
                target_need: Some(PlantNeed::Music),
                pest_rank_cleared: None,
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_zounds_bees".to_string(),
                name: "Zounds... Bees!".to_string(),
                energy_cost: 15,
                target_need: Some(PlantNeed::Pollination),
                pest_rank_cleared: None,
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_flood_magic".to_string(),
                name: "Flood of Magic".to_string(),
                energy_cost: 15,
                target_need: Some(PlantNeed::Magic),
                pest_rank_cleared: None,
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            // Pest Spells
            GardeningSpell {
                spell_id: "spell_bug_zapper".to_string(),
                name: "Bug Zapper".to_string(),
                energy_cost: 5,
                target_need: None,
                pest_rank_cleared: Some(1),
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_pest_bomb".to_string(),
                name: "Pest Bomb".to_string(),
                energy_cost: 15,
                target_need: None,
                pest_rank_cleared: Some(2),
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            GardeningSpell {
                spell_id: "spell_dragonflies".to_string(),
                name: "Dragonflies".to_string(),
                energy_cost: 25,
                target_need: None,
                pest_rank_cleared: Some(3),
                aoe_radius: 25.0,
                is_harvest: false,
                is_revive: false,
            },
            // Revive Spell
            GardeningSpell {
                spell_id: "spell_revive".to_string(),
                name: "Revive".to_string(),
                energy_cost: 15,
                target_need: None,
                pest_rank_cleared: None,
                aoe_radius: 0.0,
                is_harvest: false,
                is_revive: true,
            },
        ]
    }

    /// Registers the default gardening spell table.
    fn register_default_spells(&mut self) {
        for spell in Self::default_spells() {
            self.register_spell(spell);
        }
    }

    /// Evaluates the entire garden bed and generates the highest-priority action proposal.
    pub fn plan_next_action(&self, current_energy: u32) -> GardeningActionProposal {
        let policy = &self.config.policy;

        // 1. Priority 1: Elder Harvests (0 Energy, frees plots for replanting)
        if policy.auto_harvest_elder {
            for plant in self.plants.values() {
                if plant.stage == PlantGrowthStage::Elder {
                    return GardeningActionProposal::HarvestPlant {
                        plant_id: plant.plant_id,
                        is_elder: true,
                        target_pos: plant.position,
                    };
                }
            }
        }

        // 2. Priority 2: Mature Harvests (0 Energy, collects reagents/snacks)
        if policy.auto_harvest_mature {
            for plant in self.plants.values() {
                if plant.stage == PlantGrowthStage::Mature {
                    return GardeningActionProposal::HarvestPlant {
                        plant_id: plant.plant_id,
                        is_elder: false,
                        target_pos: plant.position,
                    };
                }
            }
        }

        // Available budget after preserving minimum reserve
        let usable_energy = current_energy.saturating_sub(policy.min_energy_reserve);

        // 3. Priority 3: Revive dead or severely wilting plants
        for plant in self.plants.values() {
            if plant.stage == PlantGrowthStage::Dead || plant.stage == PlantGrowthStage::Wilting {
                let revive_spell = self.known_spells.iter().find(|s| s.is_revive);
                if let Some(spell) = revive_spell {
                    if usable_energy >= spell.energy_cost {
                        return GardeningActionProposal::RevivePlant {
                            plant_id: plant.plant_id,
                            energy_cost: spell.energy_cost,
                            target_pos: plant.position,
                        };
                    } else {
                        return GardeningActionProposal::EnergyExhaustedGated {
                            energy_available: usable_energy,
                            energy_needed: spell.energy_cost,
                        };
                    }
                }
            }
        }

        // 4. Priority 4: Cure Harmful Pests
        if policy.auto_cure_pests {
            let mut highest_pest_rank = 0u8;
            let mut infected_plants = Vec::new();

            for plant in self.plants.values() {
                if plant.has_harmful_pest() {
                    let r = plant.pest_rank as u8;
                    if r > highest_pest_rank {
                        highest_pest_rank = r;
                    }
                    infected_plants.push(plant);
                }
            }

            if !infected_plants.is_empty() {
                // Find pest spell capable of clearing this rank
                let matching_spells: Vec<&GardeningSpell> = self
                    .known_spells
                    .iter()
                    .filter(|s| {
                        s.pest_rank_cleared
                            .map_or(false, |clr| clr >= highest_pest_rank)
                    })
                    .collect();

                // Prefer AoE if cluster threshold met
                let aoe_spell = matching_spells.iter().find(|s| s.is_aoe());
                let single_spell = matching_spells.iter().find(|s| !s.is_aoe());

                let (chosen_spell, center, affected_ids) = if let Some(spell) =
                    aoe_spell.filter(|_| infected_plants.len() >= policy.prefer_aoe_threshold)
                {
                    let (cx, cy, cz) = compute_centroid(&infected_plants);
                    let ids: Vec<u64> = infected_plants.iter().map(|p| p.plant_id).collect();
                    (spell, (cx, cy, cz), ids)
                } else if let Some(spell) = single_spell.or(aoe_spell) {
                    let p = infected_plants[0];
                    (spell, p.position, vec![p.plant_id])
                } else {
                    // No matching pest spell in spellbook
                    return GardeningActionProposal::AllPlotsSatisfied;
                };

                if usable_energy >= chosen_spell.energy_cost {
                    return GardeningActionProposal::CastPestSpell {
                        spell_id: chosen_spell.spell_id.clone(),
                        max_pest_rank: highest_pest_rank,
                        target_center: center,
                        energy_cost: chosen_spell.energy_cost,
                        plants_affected: affected_ids,
                    };
                } else {
                    return GardeningActionProposal::EnergyExhaustedGated {
                        energy_available: usable_energy,
                        energy_needed: chosen_spell.energy_cost,
                    };
                }
            }
        }

        // 5. Priority 5: Satisfy Environmental Needs (Water, Sunlight, Music, Pollination, Magic)
        if policy.auto_satisfy_needs {
            for &need in &PlantNeed::ALL {
                let needy_plants: Vec<&GardenPlant> =
                    self.plants.values().filter(|p| p.has_need(need)).collect();

                if !needy_plants.is_empty() {
                    let matching_spells: Vec<&GardeningSpell> = self
                        .known_spells
                        .iter()
                        .filter(|s| s.target_need == Some(need))
                        .collect();

                    let aoe_spell = matching_spells.iter().find(|s| s.is_aoe());
                    let single_spell = matching_spells.iter().find(|s| !s.is_aoe());

                    let (chosen_spell, center, affected_ids) = if let Some(spell) =
                        aoe_spell.filter(|_| needy_plants.len() >= policy.prefer_aoe_threshold)
                    {
                        let (cx, cy, cz) = compute_centroid(&needy_plants);
                        let ids: Vec<u64> = needy_plants.iter().map(|p| p.plant_id).collect();
                        (spell, (cx, cy, cz), ids)
                    } else if let Some(spell) = single_spell.or(aoe_spell) {
                        let p = needy_plants[0];
                        (spell, p.position, vec![p.plant_id])
                    } else {
                        continue;
                    };

                    if usable_energy >= chosen_spell.energy_cost {
                        return GardeningActionProposal::CastNeedSpell {
                            spell_id: chosen_spell.spell_id.clone(),
                            need,
                            target_center: center,
                            energy_cost: chosen_spell.energy_cost,
                            plants_affected: affected_ids,
                        };
                    } else {
                        return GardeningActionProposal::EnergyExhaustedGated {
                            energy_available: usable_energy,
                            energy_needed: chosen_spell.energy_cost,
                        };
                    }
                }
            }
        }

        GardeningActionProposal::AllPlotsSatisfied
    }

    /// Orchestrates a gardening execution cycle against clock time, current energy, and supervisory gates.
    pub fn step(
        &mut self,
        now_ms: f64,
        current_energy: u32,
        prompt_text: Option<&str>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> GardeningStepReceipt {
        // 1. Crown Shop / Energy Elixir / Crown Revive Exclusion Guard (`AGENTS.md`)
        // Dismiss pulse must dispatch unconditionally to protect player account even when supervisor is idle
        if let Some(text) = prompt_text {
            let lower = text.to_ascii_lowercase();
            if lower.contains("crown")
                || lower.contains("buy energy elixir")
                || lower.contains("elixir")
                || lower.contains("revive with crowns")
            {
                self.stats.total_crown_speedups_blocked += 1;
                return GardeningStepReceipt {
                    phase: self.phase,
                    events: vec![
                        InputEvent::KeyDown {
                            key_code: self.config.dismiss_key_code,
                        },
                        InputEvent::KeyUp {
                            key_code: self.config.dismiss_key_code,
                        },
                    ],
                    action: Some(GardeningActionProposal::CrownSpeedupBlocked),
                    crown_blocked: true,
                };
            }
        }

        // 2. Supervisory gate check
        if !supervisor.may_dispatch(verified, false) {
            return GardeningStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                action: None,
                crown_blocked: false,
            };
        }

        // 3. Debounce check
        if (now_ms - self.last_action_time_ms) < self.config.action_debounce_ms {
            return GardeningStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                action: None,
                crown_blocked: false,
            };
        }

        // 4. Plan and execute next gardening action
        let proposal = self.plan_next_action(current_energy);

        match &proposal {
            GardeningActionProposal::HarvestPlant {
                plant_id, is_elder, ..
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = GardeningSessionPhase::HarvestingCrops;

                if *is_elder {
                    self.stats.total_elder_harvests += 1;
                    // Elder harvest clears plant from bed
                    self.plants.remove(plant_id);
                } else {
                    self.stats.total_mature_harvests += 1;
                    // Mature harvest resets plant stage back to young or reduces progress
                    if let Some(p) = self.plants.get_mut(plant_id) {
                        p.stage = PlantGrowthStage::Young;
                    }
                }

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.interact_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.interact_key_code,
                    },
                ];

                GardeningStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            GardeningActionProposal::CastNeedSpell {
                need,
                energy_cost,
                plants_affected,
                ..
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = GardeningSessionPhase::SatisfyingNeeds;
                self.stats.total_energy_spent += energy_cost;

                for pid in plants_affected {
                    if let Some(p) = self.plants.get_mut(pid) {
                        p.clear_need(*need);
                        self.stats.total_needs_satisfied += 1;
                    }
                }

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.cast_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.cast_key_code,
                    },
                ];

                GardeningStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            GardeningActionProposal::CastPestSpell {
                max_pest_rank,
                energy_cost,
                plants_affected,
                ..
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = GardeningSessionPhase::CuringPests;
                self.stats.total_energy_spent += energy_cost;

                for pid in plants_affected {
                    if let Some(p) = self.plants.get_mut(pid) {
                        if (p.pest_rank as u8) <= *max_pest_rank && p.pest_rank != PestRank::Pixie {
                            p.pest_rank = PestRank::None;
                            self.stats.total_pests_cured += 1;
                        }
                    }
                }

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.cast_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.cast_key_code,
                    },
                ];

                GardeningStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            GardeningActionProposal::RevivePlant {
                plant_id,
                energy_cost,
                ..
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = GardeningSessionPhase::SatisfyingNeeds;
                self.stats.total_energy_spent += energy_cost;
                self.stats.total_plants_revived += 1;

                if let Some(p) = self.plants.get_mut(plant_id) {
                    p.stage = PlantGrowthStage::Young;
                }

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.cast_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.cast_key_code,
                    },
                ];

                GardeningStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            GardeningActionProposal::EnergyExhaustedGated { .. } => {
                self.phase = GardeningSessionPhase::EnergyDepleted;
                GardeningStepReceipt {
                    phase: self.phase,
                    events: Vec::new(),
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            GardeningActionProposal::AllPlotsSatisfied => {
                self.phase = GardeningSessionPhase::Completed;
                GardeningStepReceipt {
                    phase: self.phase,
                    events: Vec::new(),
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            GardeningActionProposal::CrownSpeedupBlocked => GardeningStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                action: Some(proposal),
                crown_blocked: true,
            },
        }
    }
}

/// Helper function to calculate 3D centroid of a set of plants.
fn compute_centroid(plants: &[&GardenPlant]) -> (f64, f64, f64) {
    if plants.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let n = plants.len() as f64;
    let sum_x: f64 = plants.iter().map(|p| p.position.0).sum();
    let sum_y: f64 = plants.iter().map(|p| p.position.1).sum();
    let sum_z: f64 = plants.iter().map(|p| p.position.2).sum();
    (sum_x / n, sum_y / n, sum_z / n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;

    fn setup_supervisor() -> DispatchSupervisor {
        let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
        sup.start(0.0);
        sup
    }

    #[test]
    fn test_plant_needs_bitmask_operations() {
        let mut plant = GardenPlant::new(101, "Couch Potatoes", (10.0, 20.0, 0.0));
        assert!(!plant.has_need(PlantNeed::Water));
        assert!(!plant.has_need(PlantNeed::Music));

        plant.add_need(PlantNeed::Water);
        plant.add_need(PlantNeed::Music);
        assert!(plant.has_need(PlantNeed::Water));
        assert!(plant.has_need(PlantNeed::Music));
        assert!(!plant.has_need(PlantNeed::Sunlight));

        plant.clear_need(PlantNeed::Water);
        assert!(!plant.has_need(PlantNeed::Water));
        assert!(plant.has_need(PlantNeed::Music));
    }

    #[test]
    fn test_zero_energy_harvest_priority() {
        let mut orch = GardeningSessionOrchestrator::new(GardeningConfig::default());
        let supervisor = setup_supervisor();

        // 1. Plant needing water
        let mut thirsty = GardenPlant::new(1, "Evil Magma Peas", (0.0, 0.0, 0.0));
        thirsty.add_need(PlantNeed::Water);
        orch.upsert_plant(thirsty);

        // 2. Elder plant ready for harvest
        let mut elder = GardenPlant::new(2, "Couch Potatoes", (5.0, 0.0, 0.0));
        elder.stage = PlantGrowthStage::Elder;
        orch.upsert_plant(elder);

        // Even with 0 available energy, Elder harvest MUST be planned first because it costs 0 energy!
        let r1 = orch.step(100.0, 0, None, &supervisor, true);
        assert_eq!(orch.stats().total_elder_harvests, 1);
        assert_eq!(r1.phase, GardeningSessionPhase::HarvestingCrops);
        assert_eq!(r1.events.len(), 2);
        assert_eq!(r1.events[0], InputEvent::KeyDown { key_code: 0x58 }); // VK_X
        assert!(orch.plant(2).is_none()); // elder harvest removed plant from bed
    }

    #[test]
    fn test_aoe_need_clustering_efficiency() {
        let mut orch = GardeningSessionOrchestrator::new(GardeningConfig::default());
        let supervisor = setup_supervisor();

        // Add 5 plants all needing Water (exceeding threshold of 3)
        for i in 0..5 {
            let mut p = GardenPlant::new(i + 1, "Couch Potatoes", (i as f64 * 2.0, 0.0, 0.0));
            p.add_need(PlantNeed::Water);
            orch.upsert_plant(p);
        }

        // Step with 50 energy: should dispatch AoE Rain Shower (15 energy) satisfying all 5 plants
        let r = orch.step(100.0, 50, None, &supervisor, true);
        assert_eq!(r.phase, GardeningSessionPhase::SatisfyingNeeds);
        assert_eq!(orch.stats().total_energy_spent, 15);
        assert_eq!(orch.stats().total_needs_satisfied, 5);

        // Verify none of the 5 plants have Water need anymore
        for i in 0..5 {
            assert!(!orch.plant(i + 1).unwrap().has_need(PlantNeed::Water));
        }
    }

    #[test]
    fn test_energy_reserve_gating() {
        let mut orch = GardeningSessionOrchestrator::new(GardeningConfig::default());
        let supervisor = setup_supervisor();

        let mut p = GardenPlant::new(1, "Key Limes", (0.0, 0.0, 0.0));
        p.add_need(PlantNeed::Sunlight);
        orch.upsert_plant(p);

        // Reserve is 10. Current energy is 11. Single spell costs 2 energy.
        // Usable energy = 11 - 10 = 1. Cannot afford 2 energy spell!
        let r = orch.step(100.0, 11, None, &supervisor, true);
        assert_eq!(r.phase, GardeningSessionPhase::EnergyDepleted);
        assert!(matches!(
            r.action,
            Some(GardeningActionProposal::EnergyExhaustedGated {
                energy_available: 1,
                energy_needed: 2
            })
        ));
        assert!(r.events.is_empty());
    }

    #[test]
    fn test_beneficial_pixie_preservation() {
        let mut orch = GardeningSessionOrchestrator::new(GardeningConfig::default());
        let supervisor = setup_supervisor();

        let mut p = GardenPlant::new(1, "Tiger Lily", (0.0, 0.0, 0.0));
        p.pest_rank = PestRank::Pixie;
        orch.upsert_plant(p);

        // Pixies are beneficial growth accelerators; orchestrator should consider all plots satisfied
        let r = orch.step(100.0, 50, None, &supervisor, true);
        assert_eq!(r.phase, GardeningSessionPhase::Completed);
        assert_eq!(orch.stats().total_pests_cured, 0);
        assert_eq!(orch.plant(1).unwrap().pest_rank, PestRank::Pixie);
    }

    #[test]
    fn test_crown_speedup_and_elixir_hard_exclusion() {
        let mut orch = GardeningSessionOrchestrator::new(GardeningConfig::default());
        let supervisor = setup_supervisor();

        // Prompt suggests buying Energy Elixir with Crowns
        let r = orch.step(
            100.0,
            50,
            Some("Buy Energy Elixir (250 Crowns)"),
            &supervisor,
            true,
        );

        assert!(r.crown_blocked);
        assert_eq!(orch.stats().total_crown_speedups_blocked, 1);
        assert_eq!(r.events.len(), 2);
        assert_eq!(r.events[0], InputEvent::KeyDown { key_code: 0x1B }); // VK_ESCAPE
        assert_eq!(r.events[1], InputEvent::KeyUp { key_code: 0x1B });
    }

    #[test]
    fn test_gardening_and_bazaar_catalog_pack_round_trip() {
        let pack = GardeningAndBazaarCatalogPack::w101_default();
        assert_eq!(pack.default_spells.len(), 14);
        assert_eq!(pack.default_recipes.len(), 3);
        assert_eq!(pack.legacy_plant_facts[0].name, "Couch Potatoes");
        let raw = serde_json::to_string_pretty(&pack).expect("serialize catalog pack");
        let decoded: GardeningAndBazaarCatalogPack =
            serde_json::from_str(&raw).expect("deserialize catalog pack");
        assert_eq!(decoded, pack);
        let orch =
            GardeningSessionOrchestrator::from_catalog_pack(GardeningConfig::default(), &decoded);
        assert_eq!(orch.config().policy, pack.gardening_policy);
    }
}
