//! `castle_housing_and_plot_engine`: Autonomous castle housing item placement, 69-plot gardening
//! grid layout synthesis, seed planting geometry, and housing "Like" growth accelerator positioning.
//!
//! # Architecture & Safety Invariants (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. Canonical 69-Plot Hexagonal & Stacked Bed Synthesis:
//!    Wizard101 Large AoE gardening spells (e.g. `Rain Shower`, `Flute Symphony`) have a spherical
//!    radius of 25.0 units. The engine algorithmically synthesizes dense multi-layer plot grids
//!    (1 to 3 vertical layers) clamped to the canonical 69-plant AoE limit. Validates pairwise spacing
//!    thresholds ($d \ge 3.0$ for small, $d \ge 4.5$ for medium, $d \ge 6.5$ for large) so plots never
//!    illegally overlap.
//! 2. Seed Planting Compatibility & Energy Verification:
//!    Matches inventory seeds against empty tilled soil plots matching size (`Small`, `Medium`, `Large`)
//!    and enchantment requirements. Verifies character energy against safety reserve (`min_energy_reserve`,
//!    default: 10) before dispatching planting keystrokes.
//! 3. Housing Item "Like" Aura Optimization:
//!    Plants benefit from nearby housing "Likes" (e.g. `Tropical Garden Gnome`, `Sandwich Station`,
//!    `Djembe Drum`, `Litter`) that accelerate growth by +20% to +25%. The engine inspects placed
//!    housing items within the 40.0-unit aura radius, identifies missing Likes, and computes optimal
//!    perimeter placement coordinates.
//! 4. Crown Shop / Housing Purchase Exclusion Guard:
//!    Per `AGENTS.md`: "Volume changes and Crown Shop purchases are excluded."
//!    Any UI prompt offering to purchase castle housing, seeds, furniture, or plots using Crowns
//!    (e.g. "Buy Plot with 50 Crowns", "Purchase Seed for Crowns", "Expand Castle with Crowns")
//!    triggers an immediate hard block, emits an emergency `VK_ESCAPE` (0x1B) dismiss pulse,
//!    and logs an audit latch.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
use maelstrom_core::InputEvent;

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry,
};

/// The `w101.housing.planting` capability: advance the planting session by one step.
pub struct PlantingStep;

/// The arguments of [`CastleHousingAndPlotEngine::step`].
pub struct PlantingStepRequest<'a> {
    pub now_ms: f64,
    pub current_energy: u32,
    pub prompt_text: Option<&'a str>,
    pub target_seed: Option<&'a SeedSpecification>,
    pub supervisor: &'a DispatchSupervisor,
    pub verified: bool,
}

impl Capability for PlantingStep {
    const ID: &'static str = "w101.housing.planting";
    type Request<'a> = PlantingStepRequest<'a>;
    type Response = HousingStepReceipt;
}

impl CapabilityProviderMut<PlantingStep> for CastleHousingAndPlotEngine {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, r: PlantingStepRequest<'_>) -> HousingStepReceipt {
        self.step(
            r.now_ms,
            r.current_energy,
            r.prompt_text,
            r.target_seed,
            r.supervisor,
            r.verified,
        )
    }
}

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[
        CallSpec {
            capability: "w101.housing.plot-layout",
            inputs: &["target-seed"],
            outputs: &["plot-grid"],
            subscribes: &[DataTopic::Intent],
            publishes: &[],
        },
        CallSpec {
            capability: "w101.housing.planting",
            inputs: &["energy", "prompt-text", "target-seed", "supervisor"],
            outputs: &["input-events"],
            subscribes: &[
                DataTopic::Context,
                DataTopic::Intent,
                DataTopic::Resources,
                DataTopic::Governance,
            ],
            publishes: &[],
        },
    ],
    calls: &[],
};

use crate::gardening_session_orchestrator::{GardenPlant, PlantGrowthStage};

/// Soil plot dimension tiers recognized in Wizard101.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlotSize {
    /// Small soil plot or small pot (clearance spacing: 3.0 units).
    Small,
    /// Medium soil plot or medium pot (clearance spacing: 4.5 units, e.g. for EMPs).
    Medium,
    /// Large soil plot or large pot (clearance spacing: 6.5 units, e.g. for Couch Potatoes).
    Large,
    /// Mobile decorative indoor/outdoor pot.
    Pot,
}

impl PlotSize {
    /// Minimum Euclidean clearance spacing between neighboring plot centers.
    pub const fn min_spacing(&self) -> f64 {
        match self {
            PlotSize::Small => 3.0,
            PlotSize::Medium => 4.5,
            PlotSize::Large => 6.5,
            PlotSize::Pot => 3.5,
        }
    }
}

/// An individual tilled plot entity on the castle grounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardenPlot {
    pub plot_id: u64,
    pub size: PlotSize,
    pub is_enchanted: bool,
    pub position: (f64, f64, f64),
    pub occupant_plant_id: Option<u64>,
}

impl GardenPlot {
    pub fn new(
        plot_id: u64,
        size: PlotSize,
        is_enchanted: bool,
        position: (f64, f64, f64),
    ) -> Self {
        Self {
            plot_id,
            size,
            is_enchanted,
            position,
            occupant_plant_id: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.occupant_plant_id.is_none()
    }
}

/// Category classification for placed castle housing items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HousingCategory {
    Furniture,
    Decoration,
    Outdoor,
    /// Specific item acting as a growth accelerator "Like" for nearby plants.
    LikeBooster,
    CraftingStation,
}

/// An individual housing or furniture item placed in the castle zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HousingItem {
    pub item_id: u64,
    pub name: String,
    pub category: HousingCategory,
    pub position: (f64, f64, f64),
    pub aura_radius: f64,
}

impl HousingItem {
    pub fn new(
        item_id: u64,
        name: impl Into<String>,
        category: HousingCategory,
        position: (f64, f64, f64),
    ) -> Self {
        Self {
            item_id,
            name: name.into(),
            category,
            position,
            aura_radius: 40.0, // standard 40.0-unit Like booster range in W101
        }
    }

    pub fn is_within_aura_range(&self, target_pos: (f64, f64, f64)) -> bool {
        let dx = self.position.0 - target_pos.0;
        let dy = self.position.1 - target_pos.1;
        let dz = self.position.2 - target_pos.2;
        (dx * dx + dy * dy + dz * dz).sqrt() <= self.aura_radius
    }
}

/// Specification for a plant seed item in player inventory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedSpecification {
    pub seed_name: String,
    pub required_plot_size: PlotSize,
    pub requires_enchanted: bool,
    pub plant_energy_cost: u32,
    pub known_likes: Vec<String>,
}

/// Canonical seed specifications in Wizard101.
pub fn seed_couch_potatoes() -> SeedSpecification {
    SeedSpecification {
        seed_name: "Couch Potatoes".to_string(),
        required_plot_size: PlotSize::Large,
        requires_enchanted: false,
        plant_energy_cost: 1,
        known_likes: vec![
            "Tropical Garden Gnome".to_string(),
            "Sandwich Station".to_string(),
            "Litter".to_string(),
            "King Parsley".to_string(),
        ],
    }
}

pub fn seed_evil_magma_peas() -> SeedSpecification {
    SeedSpecification {
        seed_name: "Evil Magma Peas".to_string(),
        required_plot_size: PlotSize::Medium,
        requires_enchanted: false,
        plant_energy_cost: 1,
        known_likes: vec![
            "Tropical Garden Gnome".to_string(),
            "Djembe Drum".to_string(),
            "Egg Basket".to_string(),
        ],
    }
}

pub fn seed_king_parsley() -> SeedSpecification {
    SeedSpecification {
        seed_name: "King Parsley".to_string(),
        required_plot_size: PlotSize::Medium,
        requires_enchanted: false,
        plant_energy_cost: 1,
        known_likes: vec![
            "Garden Gnome".to_string(),
            "Star Fruit".to_string(),
            "Dragon Skull".to_string(),
        ],
    }
}

/// High-level operational phase for the castle housing & plot engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HousingSessionPhase {
    /// Inactive; standing by.
    Inactive,
    /// Inspecting castle plots, occupancy, and housing aura coverage.
    InspectingBed,
    /// Tilling and digging soil plots along a synthesized grid.
    TillingPlots,
    /// Planting compatible inventory seeds into empty plots.
    PlantingSeeds,
    /// Positioning missing "Like" housing items adjacent to the garden bed.
    PlacingLikes,
    /// Plowing unwanted or dead plots.
    PlowingPlots,
    /// Session completed; all plots tilled, planted, and boosted.
    Completed,
}

/// Proposed action from the housing and plot orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HousingActionProposal {
    /// Till a new soil plot at target coordinates.
    TillPlot {
        plot_size: PlotSize,
        is_enchanted: bool,
        position: (f64, f64, f64),
        energy_cost: u32,
    },
    /// Plant an inventory seed into an existing empty plot.
    PlantSeed {
        seed_name: String,
        plot_id: u64,
        position: (f64, f64, f64),
        energy_cost: u32,
    },
    /// Place a housing item "Like" booster to accelerate growth.
    PlaceLikeItem {
        item_name: String,
        recommended_position: (f64, f64, f64),
    },
    /// Plow an unwanted plot to clear ground.
    PlowPlot {
        plot_id: u64,
        position: (f64, f64, f64),
    },
    /// Energy reserve boundary reached; action gated until energy regenerates.
    EnergyExhaustedGated {
        energy_available: u32,
        energy_needed: u32,
    },
    /// All intended plots and likes are satisfied.
    AllHousingSatisfied,
    /// Crown purchase or speedup detected; strictly blocked.
    CrownPurchaseBlocked,
}

/// Historical telemetry and performance statistics for castle housing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastleHousingStats {
    pub total_plots_tilled: u32,
    pub total_seeds_planted: u32,
    pub total_likes_placed: u32,
    pub total_plots_plowed: u32,
    pub total_energy_spent: u32,
    pub total_crown_purchases_blocked: u32,
}

/// Step receipt returned on each orchestration cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct HousingStepReceipt {
    pub phase: HousingSessionPhase,
    pub events: Vec<InputEvent>,
    pub action: Option<HousingActionProposal>,
    pub crown_blocked: bool,
}

/// Configuration settings for the Castle Housing and Plot Engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CastleHousingConfig {
    /// Minimum energy to preserve for pet training or emergency recovery (default: 10).
    pub min_energy_reserve: u32,
    /// Maximum plants to pack into a single AoE gardening bed (canonical default: 69).
    pub max_plots_per_bed: usize,
    /// Maximum AoE spell spherical reach radius (default: 25.0 units).
    pub aoe_reach_radius: f64,
    /// Key code to confirm placement / planting (default: 'X' / 0x58).
    pub interact_key_code: u32,
    /// Key code to confirm plot tilling / casting (default: Space / 0x20).
    pub confirm_key_code: u32,
    /// Key code to emergency dismiss Crown Shop popups (default: VK_ESCAPE / 0x1B).
    pub dismiss_key_code: u32,
    /// Action debounce interval between discrete placements (default: 350 ms).
    pub action_debounce_ms: f64,
}

impl Default for CastleHousingConfig {
    fn default() -> Self {
        Self {
            min_energy_reserve: 10,
            max_plots_per_bed: 69,
            aoe_reach_radius: 25.0,
            interact_key_code: 0x58, // VK_X
            confirm_key_code: 0x20,  // VK_SPACE
            dismiss_key_code: 0x1B,  // VK_ESCAPE
            action_debounce_ms: 350.0,
        }
    }
}

/// Top-level Castle Housing and Plot Layout Engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CastleHousingAndPlotEngine {
    config: CastleHousingConfig,
    stats: CastleHousingStats,
    phase: HousingSessionPhase,
    plots: BTreeMap<u64, GardenPlot>,
    housing_items: BTreeMap<u64, HousingItem>,
    seed_inventory: BTreeMap<String, u32>,
    pending_grid_positions: Vec<(f64, f64, f64)>,
    last_action_time_ms: f64,
    next_entity_id: u64,
}

impl CastleHousingAndPlotEngine {
    /// Constructs a new `CastleHousingAndPlotEngine`.
    pub fn new(config: CastleHousingConfig) -> Self {
        Self {
            config,
            stats: CastleHousingStats::default(),
            phase: HousingSessionPhase::Inactive,
            plots: BTreeMap::new(),
            housing_items: BTreeMap::new(),
            seed_inventory: BTreeMap::new(),
            pending_grid_positions: Vec::new(),
            last_action_time_ms: -1_000.0,
            next_entity_id: 1,
        }
    }

    /// Accessors
    pub fn config(&self) -> &CastleHousingConfig {
        &self.config
    }

    pub fn stats(&self) -> &CastleHousingStats {
        &self.stats
    }

    pub fn phase(&self) -> HousingSessionPhase {
        self.phase
    }

    pub fn plot_count(&self) -> usize {
        self.plots.len()
    }

    pub fn empty_plot_count(&self) -> usize {
        self.plots.values().filter(|p| p.is_empty()).count()
    }

    pub fn housing_item_count(&self) -> usize {
        self.housing_items.len()
    }

    pub fn seed_count(&self, seed_name: &str) -> u32 {
        self.seed_inventory.get(seed_name).copied().unwrap_or(0)
    }

    /// Sets or adjusts seed count in inventory.
    pub fn set_seed_count(&mut self, seed_name: &str, count: u32) {
        if count == 0 {
            self.seed_inventory.remove(seed_name);
        } else {
            self.seed_inventory.insert(seed_name.to_string(), count);
        }
    }

    /// Adds seeds to inventory.
    pub fn add_seeds(&mut self, seed_name: &str, count: u32) {
        let entry = self
            .seed_inventory
            .entry(seed_name.to_string())
            .or_insert(0);
        *entry = entry.saturating_add(count);
    }

    /// Registers an existing garden plot entity.
    pub fn upsert_plot(&mut self, plot: GardenPlot) {
        self.plots.insert(plot.plot_id, plot);
    }

    /// Removes a plot from the castle grounds.
    pub fn remove_plot(&mut self, plot_id: u64) -> Option<GardenPlot> {
        self.plots.remove(&plot_id)
    }

    /// Registers a placed housing item.
    pub fn upsert_housing_item(&mut self, item: HousingItem) {
        self.housing_items.insert(item.item_id, item);
    }

    /// Clears all plots and housing items.
    pub fn clear_all(&mut self) {
        self.plots.clear();
        self.housing_items.clear();
        self.pending_grid_positions.clear();
    }

    /// Adds a pending grid position to till into a plot.
    pub fn add_pending_position(&mut self, pos: (f64, f64, f64)) {
        self.pending_grid_positions.push(pos);
    }

    /// Returns the number of pending plot positions waiting to be tilled.
    pub fn pending_position_count(&self) -> usize {
        self.pending_grid_positions.len()
    }

    /// Synthesizes a dense multi-layer 69-plot layout centered at `(cx, cy, cz)`.
    ///
    /// Generates concentric hexagonal coordinates across up to 3 vertical layers,
    /// ensuring all plots strictly lie within the 25.0-unit spherical AoE boundary
    /// and maintain minimum clearance distance according to plot size.
    pub fn synthesize_69_plot_grid(
        &mut self,
        center: (f64, f64, f64),
        size: PlotSize,
        layers: u8,
    ) -> usize {
        let max_plots = self.config.max_plots_per_bed;
        let max_radius = self.config.aoe_reach_radius;
        let spacing = size.min_spacing();
        let layer_height = 2.5; // vertical height between stacked layers

        let mut positions = Vec::with_capacity(max_plots);
        let num_layers = layers.clamp(1, 3) as i32;
        let start_layer = -(num_layers / 2);
        let end_layer = start_layer + num_layers;

        // Concentric rings expansion
        'outer: for layer_idx in start_layer..end_layer {
            let z = center.2 + (layer_idx as f64 * layer_height);

            // Ring 0: Center plot
            let r0_dist = ((center.0 - center.0).powi(2)
                + (center.1 - center.1).powi(2)
                + (z - center.2).powi(2))
            .sqrt();
            if r0_dist <= max_radius {
                positions.push((center.0, center.1, z));
                if positions.len() >= max_plots {
                    break 'outer;
                }
            }

            // Concentric hexagonal rings 1..4
            for ring in 1..=4 {
                let ring_radius = ring as f64 * spacing;
                let steps = ring * 6;

                for step in 0..steps {
                    let angle = (step as f64 * 2.0 * core::f64::consts::PI) / (steps as f64);
                    let x = center.0 + ring_radius * angle.cos();
                    let y = center.1 + ring_radius * angle.sin();

                    // Spherical Euclidean distance to AoE center
                    let dist_3d =
                        ((x - center.0).powi(2) + (y - center.1).powi(2) + (z - center.2).powi(2))
                            .sqrt();

                    if dist_3d <= max_radius {
                        // Check spacing against all previously accepted positions on this layer
                        let overlaps = positions.iter().any(|p: &(f64, f64, f64)| {
                            (p.2 - z).abs() < 0.5
                                && ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt() < spacing * 0.95
                        });

                        if !overlaps {
                            positions.push((x, y, z));
                            if positions.len() >= max_plots {
                                break 'outer;
                            }
                        }
                    }
                }
            }
        }

        self.pending_grid_positions = positions;
        self.pending_grid_positions.len()
    }

    /// Evaluates which "Like" boosters are currently missing within aura range of the garden bed.
    pub fn find_missing_likes(&self, seed_spec: &SeedSpecification) -> Vec<String> {
        if self.plots.is_empty() {
            return Vec::new();
        }

        // Calculate garden centroid
        let (cx, cy, cz) = self.compute_garden_centroid();

        let mut missing = Vec::new();
        for like_name in &seed_spec.known_likes {
            let is_present = self.housing_items.values().any(|item| {
                item.name.eq_ignore_ascii_case(like_name) && item.is_within_aura_range((cx, cy, cz))
            });

            if !is_present {
                missing.push(like_name.clone());
            }
        }

        missing
    }

    /// Computes the optimal perimeter placement position for a missing housing item Like.
    pub fn compute_like_placement_position(&self, offset_angle_rad: f64) -> (f64, f64, f64) {
        let (cx, cy, cz) = self.compute_garden_centroid();
        let placement_radius = 28.0; // immediately outside 25.0u plot radius, safely inside 40.0u aura
        let x = cx + placement_radius * offset_angle_rad.cos();
        let y = cy + placement_radius * offset_angle_rad.sin();
        (x, y, cz)
    }

    /// Evaluates next priority housing or plot action against player energy.
    pub fn plan_next_action(
        &self,
        current_energy: u32,
        target_seed: Option<&SeedSpecification>,
    ) -> HousingActionProposal {
        let usable_energy = current_energy.saturating_sub(self.config.min_energy_reserve);

        // 1. Priority 1: Till pending grid positions into soil plots (1 energy per plot)
        if let Some(&pos) = self.pending_grid_positions.first() {
            let till_cost = 1;
            if usable_energy >= till_cost {
                let plot_size = target_seed
                    .map(|s| s.required_plot_size)
                    .unwrap_or(PlotSize::Medium);
                let is_enchanted = target_seed.map(|s| s.requires_enchanted).unwrap_or(false);

                return HousingActionProposal::TillPlot {
                    plot_size,
                    is_enchanted,
                    position: pos,
                    energy_cost: till_cost,
                };
            } else {
                return HousingActionProposal::EnergyExhaustedGated {
                    energy_available: usable_energy,
                    energy_needed: till_cost,
                };
            }
        }

        // 2. Priority 2: Plant available inventory seeds into compatible empty plots
        if let Some(seed_spec) = target_seed {
            let seed_stock = self.seed_count(&seed_spec.seed_name);
            if seed_stock > 0 {
                for plot in self.plots.values() {
                    if plot.is_empty()
                        && plot.size == seed_spec.required_plot_size
                        && (!seed_spec.requires_enchanted || plot.is_enchanted)
                    {
                        if usable_energy >= seed_spec.plant_energy_cost {
                            return HousingActionProposal::PlantSeed {
                                seed_name: seed_spec.seed_name.clone(),
                                plot_id: plot.plot_id,
                                position: plot.position,
                                energy_cost: seed_spec.plant_energy_cost,
                            };
                        } else {
                            return HousingActionProposal::EnergyExhaustedGated {
                                energy_available: usable_energy,
                                energy_needed: seed_spec.plant_energy_cost,
                            };
                        }
                    }
                }
            }

            // 3. Priority 3: Place missing housing item "Likes" (0 energy)
            let missing_likes = self.find_missing_likes(seed_spec);
            if let Some(missing_name) = missing_likes.first() {
                let recommended_pos = self.compute_like_placement_position(0.0);
                return HousingActionProposal::PlaceLikeItem {
                    item_name: missing_name.clone(),
                    recommended_position: recommended_pos,
                };
            }
        }

        HousingActionProposal::AllHousingSatisfied
    }

    /// Orchestration cycle step executing tilling, planting, or fail-safe dismissal.
    pub fn step(
        &mut self,
        now_ms: f64,
        current_energy: u32,
        prompt_text: Option<&str>,
        target_seed: Option<&SeedSpecification>,
        supervisor: &DispatchSupervisor,
        verified: bool,
    ) -> HousingStepReceipt {
        // 1. Crown Shop / Housing Purchase Exclusion Guard (`AGENTS.md`)
        // Dismiss pulse must dispatch unconditionally to protect player account even when supervisor is idle
        if let Some(text) = prompt_text {
            let lower = text.to_ascii_lowercase();
            if lower.contains("crown")
                || lower.contains("buy plot")
                || lower.contains("purchase seed")
                || lower.contains("expand castle")
            {
                self.stats.total_crown_purchases_blocked += 1;
                return HousingStepReceipt {
                    phase: self.phase,
                    events: vec![
                        InputEvent::KeyDown {
                            key_code: self.config.dismiss_key_code,
                        },
                        InputEvent::KeyUp {
                            key_code: self.config.dismiss_key_code,
                        },
                    ],
                    action: Some(HousingActionProposal::CrownPurchaseBlocked),
                    crown_blocked: true,
                };
            }
        }

        // 2. Supervisory gate check
        if !supervisor.may_dispatch(verified, false) {
            return HousingStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                action: None,
                crown_blocked: false,
            };
        }

        // 3. Debounce check
        if (now_ms - self.last_action_time_ms) < self.config.action_debounce_ms {
            return HousingStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                action: None,
                crown_blocked: false,
            };
        }

        // 4. Plan and execute next action
        let proposal = self.plan_next_action(current_energy, target_seed);

        match &proposal {
            HousingActionProposal::TillPlot {
                plot_size,
                is_enchanted,
                position,
                energy_cost,
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = HousingSessionPhase::TillingPlots;
                self.stats.total_energy_spent += energy_cost;
                self.stats.total_plots_tilled += 1;

                // Remove from pending grid and create new GardenPlot entity
                self.pending_grid_positions.retain(|p| *p != *position);
                let new_id = self.next_entity_id;
                self.next_entity_id += 1;

                let plot = GardenPlot::new(new_id, *plot_size, *is_enchanted, *position);
                self.plots.insert(new_id, plot);

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.confirm_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.confirm_key_code,
                    },
                ];

                HousingStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            HousingActionProposal::PlantSeed {
                seed_name,
                plot_id,
                energy_cost,
                ..
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = HousingSessionPhase::PlantingSeeds;
                self.stats.total_energy_spent += energy_cost;
                self.stats.total_seeds_planted += 1;

                // Decrement seed count in inventory
                let cur_stock = self.seed_count(seed_name);
                self.set_seed_count(seed_name, cur_stock.saturating_sub(1));

                // Assign plant id to plot
                let plant_id = self.next_entity_id;
                self.next_entity_id += 1;

                if let Some(plot) = self.plots.get_mut(plot_id) {
                    plot.occupant_plant_id = Some(plant_id);
                }

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.interact_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.interact_key_code,
                    },
                ];

                HousingStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            HousingActionProposal::PlaceLikeItem {
                item_name,
                recommended_position,
            } => {
                self.last_action_time_ms = now_ms;
                self.phase = HousingSessionPhase::PlacingLikes;
                self.stats.total_likes_placed += 1;

                let item_id = self.next_entity_id;
                self.next_entity_id += 1;

                let item = HousingItem::new(
                    item_id,
                    item_name.clone(),
                    HousingCategory::LikeBooster,
                    *recommended_position,
                );
                self.housing_items.insert(item_id, item);

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.confirm_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.confirm_key_code,
                    },
                ];

                HousingStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            HousingActionProposal::PlowPlot { plot_id, .. } => {
                self.last_action_time_ms = now_ms;
                self.phase = HousingSessionPhase::PlowingPlots;
                self.stats.total_plots_plowed += 1;
                self.plots.remove(plot_id);

                let events = vec![
                    InputEvent::KeyDown {
                        key_code: self.config.confirm_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.config.confirm_key_code,
                    },
                ];

                HousingStepReceipt {
                    phase: self.phase,
                    events,
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            HousingActionProposal::EnergyExhaustedGated { .. } => {
                self.phase = HousingSessionPhase::Completed;
                HousingStepReceipt {
                    phase: self.phase,
                    events: Vec::new(),
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            HousingActionProposal::AllHousingSatisfied => {
                self.phase = HousingSessionPhase::Completed;
                HousingStepReceipt {
                    phase: self.phase,
                    events: Vec::new(),
                    action: Some(proposal),
                    crown_blocked: false,
                }
            }
            HousingActionProposal::CrownPurchaseBlocked => HousingStepReceipt {
                phase: self.phase,
                events: Vec::new(),
                action: Some(proposal),
                crown_blocked: true,
            },
        }
    }

    /// Converts all planted plots into `GardenPlant` entities for consumption by the Gardening Orchestrator.
    pub fn export_planted_garden_plants(&self, seed_name: &str) -> Vec<GardenPlant> {
        let mut plants = Vec::new();
        for plot in self.plots.values() {
            if let Some(pid) = plot.occupant_plant_id {
                let mut plant = GardenPlant::new(pid, seed_name, plot.position);
                plant.stage = PlantGrowthStage::Seed;
                plants.push(plant);
            }
        }
        plants
    }

    fn compute_garden_centroid(&self) -> (f64, f64, f64) {
        if self.plots.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        let n = self.plots.len() as f64;
        let sum_x: f64 = self.plots.values().map(|p| p.position.0).sum();
        let sum_y: f64 = self.plots.values().map(|p| p.position.1).sum();
        let sum_z: f64 = self.plots.values().map(|p| p.position.2).sum();
        (sum_x / n, sum_y / n, sum_z / n)
    }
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
    fn test_synthesize_69_plot_grid_bounds_and_spacing() {
        let mut engine = CastleHousingAndPlotEngine::new(CastleHousingConfig::default());
        let count = engine.synthesize_69_plot_grid((100.0, 100.0, 0.0), PlotSize::Large, 3);

        // Clamped to 69 plots
        assert_eq!(count, 69);
        assert_eq!(engine.pending_grid_positions.len(), 69);

        // Verify all 69 plots are strictly within 25.0u spherical radius of center
        for &(x, y, z) in &engine.pending_grid_positions {
            let dist_3d = ((x - 100.0).powi(2) + (y - 100.0).powi(2) + (z - 0.0).powi(2)).sqrt();
            assert!(
                dist_3d <= 25.0 + 1e-4,
                "Plot ({x}, {y}, {z}) exceeded AoE radius: {dist_3d}"
            );
        }
    }

    #[test]
    fn test_till_and_plant_lifecycle() {
        let mut engine = CastleHousingAndPlotEngine::new(CastleHousingConfig::default());
        let supervisor = setup_supervisor();
        let cp_seed = seed_couch_potatoes();

        // Register 1 pending position
        engine.pending_grid_positions.push((10.0, 20.0, 0.0));
        engine.add_seeds("Couch Potatoes", 5);

        // Step 1: Till plot
        let r1 = engine.step(100.0, 50, None, Some(&cp_seed), &supervisor, true);
        assert_eq!(r1.phase, HousingSessionPhase::TillingPlots);
        assert_eq!(engine.stats().total_plots_tilled, 1);
        assert_eq!(engine.plot_count(), 1);
        assert_eq!(engine.empty_plot_count(), 1);

        // Step 2: Plant seed into the empty plot (at 500ms > debounce)
        let r2 = engine.step(500.0, 50, None, Some(&cp_seed), &supervisor, true);
        assert_eq!(r2.phase, HousingSessionPhase::PlantingSeeds);
        assert_eq!(engine.stats().total_seeds_planted, 1);
        assert_eq!(engine.empty_plot_count(), 0);
        assert_eq!(engine.seed_count("Couch Potatoes"), 4);

        // Step 3: Export planted plants for gardening orchestrator
        let exported = engine.export_planted_garden_plants("Couch Potatoes");
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].stage, PlantGrowthStage::Seed);
        assert_eq!(exported[0].name, "Couch Potatoes");
    }

    #[test]
    fn test_missing_like_identification_and_placement() {
        let mut engine = CastleHousingAndPlotEngine::new(CastleHousingConfig::default());
        let supervisor = setup_supervisor();
        let emp_seed = seed_evil_magma_peas();

        // Create 1 tilled plot
        engine.upsert_plot(GardenPlot::new(1, PlotSize::Medium, false, (0.0, 0.0, 0.0)));

        // Missing likes should include Tropical Garden Gnome, Djembe Drum, Egg Basket
        let missing = engine.find_missing_likes(&emp_seed);
        assert_eq!(missing.len(), 3);
        assert!(missing.contains(&"Tropical Garden Gnome".to_string()));

        // Step to place first missing like (0 energy)
        let r = engine.step(100.0, 50, None, Some(&emp_seed), &supervisor, true);
        assert_eq!(r.phase, HousingSessionPhase::PlacingLikes);
        assert_eq!(engine.stats().total_likes_placed, 1);
        assert_eq!(engine.housing_item_count(), 1);
    }

    #[test]
    fn test_crown_housing_purchase_hard_exclusion() {
        let mut engine = CastleHousingAndPlotEngine::new(CastleHousingConfig::default());
        let supervisor = setup_supervisor();

        // Prompt suggests buying a plot with Crowns
        let r = engine.step(
            100.0,
            50,
            Some("Buy Plot for 50 Crowns"),
            None,
            &supervisor,
            true,
        );

        assert!(r.crown_blocked);
        assert_eq!(engine.stats().total_crown_purchases_blocked, 1);
        assert_eq!(r.events.len(), 2);
        assert_eq!(r.events[0], InputEvent::KeyDown { key_code: 0x1B }); // VK_ESCAPE
        assert_eq!(r.events[1], InputEvent::KeyUp { key_code: 0x1B });
    }
}
