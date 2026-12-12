//! `garden_circle_builder`: Single-Layer Advanced-Movement Circle Garden Setup Planner
//! (`69`, `68`, `66`, `60`, and `56`-plot layouts).
//!
//! Encodes the modern Wizard101 single-layer gardening setup workflow:
//! - Uses **Advanced Movement** on a flat rug/table (`SingleLayerAdvancedMovement`, constant `z`)
//!   instead of legacy 3-tier crate stacking so Large Area spells (`25.0u` radius) cover every plot
//!   on one flat plane without cursor-height drift.
//! - **`CenterTarget68`** leaves dead-center `(cx, cy, cz)` open for a `"Garden Gnome"`,
//!   `"Lamppost"`, or other targeting item so AoE spells always lock onto the exact geometric center
//!   (ideal for `Ultra King Parsley`, `Evil Magma Peas`, and `Couch Potatoes`).
//! - **`Symmetric66` / `Margin60` / `Compact56`** pull outer rings inward (`<= 22.5u`) for symmetric
//!   margin of error inside the `25.0u` Large Area spell ring.
//! - Hard-blocks any Crown Shop / Energy Elixir / Crown Plot prompt (`ESCAPE`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.gardening.circle-plan",
        inputs: &["preset", "plot-count"],
        outputs: &["setup-steps"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::castle_housing_and_plot_engine::{
    seed_couch_potatoes, seed_evil_magma_peas, seed_king_parsley, PlotSize, SeedSpecification,
};

fn default_center() -> (f64, f64, f64) {
    (0.0, 0.0, 0.0)
}

fn default_large_aoe_radius() -> f64 {
    25.0
}

fn default_rug_name() -> String {
    "Large Tatami Floor Mat".to_string()
}

fn default_center_target_item() -> String {
    "Garden Gnome".to_string()
}

fn default_max_energy() -> u32 {
    100
}

/// The W101 pack's gardening reserve (`gardening_and_bazaar_catalog.json`), read through
/// [`GardeningPolicy`](crate::gardening_session_orchestrator::GardeningPolicy), whose fail-closed
/// reserve is unreachable, so nothing is spent if the pack fails to parse.
fn default_min_energy_reserve() -> u32 {
    crate::gardening_session_orchestrator::GardeningPolicy::default().min_energy_reserve
}

fn default_true() -> bool {
    true
}

fn default_outdoor_item_cap() -> u32 {
    450
}

fn default_circle_count() -> u8 {
    1
}

fn default_adv_clicks() -> u8 {
    4
}

fn default_gardening_rank() -> u8 {
    15
}

/// Canonical Wizard101 Large Area circle layout preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GardenCirclePreset {
    /// Mathematical cap: 69 plants (`1 + 6 + 12 + 18 + 24 + 8`).
    Max69SingleLayer,
    /// Dead-center left open for a targeting prop (Garden Gnome / Lamppost): 68 plants.
    CenterTarget68,
    /// Symmetric margin-of-error circle dropping 3 edge slots: 66 plants.
    Symmetric66,
    /// Symmetric 4-ring setup: 60 plants.
    Margin60,
    /// Tighter symmetric circle with generous spell-edge clearance: 56 plants.
    Compact56,
}

impl GardenCirclePreset {
    pub const fn plot_count(self) -> usize {
        match self {
            GardenCirclePreset::Max69SingleLayer => 69,
            GardenCirclePreset::CenterTarget68 => 68,
            GardenCirclePreset::Symmetric66 => 66,
            GardenCirclePreset::Margin60 => 60,
            GardenCirclePreset::Compact56 => 56,
        }
    }

    pub const fn leaves_center_target_open(self) -> bool {
        matches!(
            self,
            GardenCirclePreset::CenterTarget68
                | GardenCirclePreset::Symmetric66
                | GardenCirclePreset::Margin60
                | GardenCirclePreset::Compact56
        )
    }

    const fn ring_counts(self) -> &'static [usize] {
        match self {
            // Includes dead-center ring-0 slot (`1`) + 5 concentric rings = 69
            GardenCirclePreset::Max69SingleLayer => &[1, 6, 12, 18, 24, 8],
            // Dead-center kept open for Garden Gnome / Lamppost (`0` center plants) + 5 concentric rings = 68
            GardenCirclePreset::CenterTarget68 => &[0, 6, 12, 18, 24, 8],
            // Tighter 4-ring symmetric margin layout (`0` center plants) = 66
            GardenCirclePreset::Symmetric66 => &[0, 6, 12, 18, 30],
            // Pure hex 4-ring layout (`0` center plants) = 60
            GardenCirclePreset::Margin60 => &[0, 6, 12, 18, 24],
            // Compact margin layout (`0` center plants) = 56
            GardenCirclePreset::Compact56 => &[0, 6, 12, 16, 22],
        }
    }

    const fn effective_outer_radius(self, large_aoe_radius: f64) -> f64 {
        let cap = if large_aoe_radius > 5.0 {
            large_aoe_radius
        } else {
            25.0
        };
        match self {
            GardenCirclePreset::Max69SingleLayer => cap - 1.2,
            GardenCirclePreset::CenterTarget68 => cap - 1.4,
            GardenCirclePreset::Symmetric66 => cap - 2.2,
            GardenCirclePreset::Margin60 => cap - 2.8,
            GardenCirclePreset::Compact56 => cap - 3.4,
        }
    }
}

/// Crop template configuring soil size, Enchanted Soil requirement, and Like items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GardenCropPreset {
    CouchPotatoes,
    EvilMagmaPeas,
    UltraKingParsley,
    KingParsley,
    Custom {
        seed_name: String,
        plot_size: PlotSize,
        requires_enchanted: bool,
        plant_energy_cost: u32,
        known_likes: Vec<String>,
    },
}

impl GardenCropPreset {
    pub fn into_spec(&self) -> SeedSpecification {
        match self {
            GardenCropPreset::CouchPotatoes => seed_couch_potatoes(),
            GardenCropPreset::EvilMagmaPeas => seed_evil_magma_peas(),
            GardenCropPreset::UltraKingParsley => SeedSpecification {
                seed_name: "Ultra King Parsley".to_string(),
                required_plot_size: PlotSize::Medium,
                requires_enchanted: true,
                plant_energy_cost: 1,
                known_likes: vec![
                    "Garden Gnome".to_string(),
                    "Star Fruit".to_string(),
                    "Litter".to_string(),
                    "Pixie".to_string(),
                ],
            },
            GardenCropPreset::KingParsley => seed_king_parsley(),
            GardenCropPreset::Custom {
                seed_name,
                plot_size,
                requires_enchanted,
                plant_energy_cost,
                known_likes,
            } => SeedSpecification {
                seed_name: seed_name.clone(),
                required_plot_size: *plot_size,
                requires_enchanted: *requires_enchanted,
                plant_energy_cost: *plant_energy_cost,
                known_likes: known_likes.clone(),
            },
        }
    }
}

/// Placement build technique. Modern setups use `SingleLayerAdvancedMovement`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GardenBuildMethod {
    SingleLayerAdvancedMovement,
    LegacyThreeLayerStack,
}

/// Request payload for `housing.plan-garden-circle`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GardenCirclePlanRequest {
    pub preset: GardenCirclePreset,
    pub crop: GardenCropPreset,
    pub method: GardenBuildMethod,
    #[serde(default = "default_center")]
    pub center: (f64, f64, f64),
    #[serde(default = "default_large_aoe_radius")]
    pub large_aoe_radius: f64,
    #[serde(default = "default_true")]
    pub place_support_rug: bool,
    #[serde(default = "default_rug_name")]
    pub support_rug_name: String,
    #[serde(default = "default_true")]
    pub remove_support_rug_before_planting: bool,
    #[serde(default = "default_adv_clicks")]
    pub advanced_movement_clicks: u8,
    pub float_king_parsley_rug_z_only: bool,
    #[serde(default = "default_center_target_item")]
    pub center_target_item: String,
    pub place_entry_teleporter: bool,
    #[serde(default = "default_center")]
    pub teleporter_spawn_pos: (f64, f64, f64),
    #[serde(default = "default_center")]
    pub casting_tile_pos: (f64, f64, f64),
    #[serde(default = "default_outdoor_item_cap")]
    pub outdoor_item_cap: u32,
    #[serde(default = "default_circle_count")]
    pub planned_circle_count: u8,
    #[serde(default = "default_gardening_rank")]
    pub gardening_rank: u8,
    pub current_energy: u32,
    #[serde(default = "default_max_energy")]
    pub max_energy: u32,
    #[serde(default = "default_min_energy_reserve")]
    pub min_energy_reserve: u32,
    pub active_ui_prompt_text: Option<String>,
}

impl Default for GardenCirclePlanRequest {
    fn default() -> Self {
        Self {
            preset: GardenCirclePreset::CenterTarget68,
            crop: GardenCropPreset::UltraKingParsley,
            method: GardenBuildMethod::SingleLayerAdvancedMovement,
            center: (0.0, 0.0, 0.0),
            large_aoe_radius: 25.0,
            place_support_rug: true,
            support_rug_name: "Low Square Table".to_string(),
            remove_support_rug_before_planting: true,
            advanced_movement_clicks: 4,
            float_king_parsley_rug_z_only: false,
            center_target_item: default_center_target_item(),
            place_entry_teleporter: false,
            teleporter_spawn_pos: (0.0, -32.0, 0.0),
            casting_tile_pos: (0.0, -26.0, 0.0),
            outdoor_item_cap: 450,
            planned_circle_count: 1,
            gardening_rank: 15,
            current_energy: 100,
            max_energy: 100,
            min_energy_reserve: default_min_energy_reserve(),
            active_ui_prompt_text: None,
        }
    }
}

/// Deterministic plot placement slot in the circle layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardenCirclePlotSlot {
    pub slot_index: usize,
    pub ring_index: usize,
    pub position: (f64, f64, f64),
    pub radius_from_center: f64,
    pub angle_deg: f64,
    pub plot_size: PlotSize,
    pub requires_enchanted: bool,
    pub is_canary_plot: bool,
}

/// Ordered setup instruction emitted by `build_garden_circle_plan`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GardenCircleSetupStep {
    AbortCrownPrompt {
        dismiss_key: String,
        detected_prompt: String,
    },
    EnableAdvancedMovement {
        flat_layer_z: f64,
        clicks_at_max_sensitivity: u8,
    },
    PlaceEntryTeleporterPad {
        teleporter_name: String,
        from_spawn: (f64, f64, f64),
        to_casting_tile: (f64, f64, f64),
    },
    PlaceSupportRug {
        rug_name: String,
        position: (f64, f64, f64),
    },
    FloatLikeRugZAxisOnly {
        rug_name: String,
        z_delta: f64,
    },
    PlaceCenterTargetAnchor {
        item_name: String,
        position: (f64, f64, f64),
    },
    TillOverlappedPlot {
        slot_index: usize,
        ring_index: usize,
        position: (f64, f64, f64),
        plot_size: PlotSize,
        requires_enchanted: bool,
    },
    RemoveSupportBeforePlanting {
        rug_name: String,
    },
    TuckLikeBooster {
        item_name: String,
        position: (f64, f64, f64),
        tucked_underneath: bool,
    },
    CastPlantAll {
        seed_name: String,
        plot_count: usize,
        energy_cost: u32,
    },
}

/// Complete single-layer circle garden construction & energy-budgeted planting plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GardenCirclePlan {
    pub blocked_by_crown_guard: bool,
    pub preset: GardenCirclePreset,
    pub method: GardenBuildMethod,
    pub seed_name: String,
    pub target_plot_count: usize,
    pub single_layer_flat_z: f64,
    pub leaves_center_target_open: bool,
    pub center_target_item: Option<String>,
    pub canary_plot_position: Option<(f64, f64, f64)>,
    pub effective_max_radius: f64,
    pub spell_reach_radius: f64,
    pub total_till_energy: u32,
    pub total_plant_energy: u32,
    pub replant_energy_tax: u32,
    pub housing_spaces_per_circle: u32,
    pub total_housing_spaces_used: u32,
    pub fits_outdoor_item_cap: bool,
    pub prefers_plant_all: bool,
    pub prefers_48h_large_area_spells: bool,
    pub triangle_shared_likes_center: Option<(f64, f64, f64)>,
    pub estimated_energy_cycles: u32,
    pub slots: Vec<GardenCirclePlotSlot>,
    pub steps: Vec<GardenCircleSetupStep>,
    pub rationale: String,
}

fn contains_crown_prompt(prompt: Option<&str>) -> Option<String> {
    let raw = prompt?;
    let lower = raw.to_ascii_lowercase();
    if lower.contains("crown")
        || lower.contains("energy elixir")
        || lower.contains("buy with")
        || lower.contains("speed up")
    {
        Some(raw.to_string())
    } else {
        None
    }
}

/// `no_std`-compatible Newton-Raphson square root.
fn sqrt_f64(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = if x > 1.0 { x * 0.5 } else { 1.0 };
    for _ in 0..16 {
        g = 0.5 * (g + x / g);
    }
    g
}

/// `no_std`-compatible `(sin, cos)` via range reduction and 7-term Taylor polynomial.
fn sin_cos_f64(angle_rad: f64) -> (f64, f64) {
    let two_pi = 2.0 * core::f64::consts::PI;
    let mut x = angle_rad % two_pi;
    if x > core::f64::consts::PI {
        x -= two_pi;
    } else if x < -core::f64::consts::PI {
        x += two_pi;
    }

    let sin_val = taylor_sin(x);
    let cos_val = taylor_sin(x + core::f64::consts::FRAC_PI_2);
    (sin_val, cos_val)
}

fn taylor_sin(mut x: f64) -> f64 {
    let pi = core::f64::consts::PI;
    if x > core::f64::consts::FRAC_PI_2 {
        x = pi - x;
    } else if x < -core::f64::consts::FRAC_PI_2 {
        x = -pi - x;
    }
    let x2 = x * x;
    let x3 = x * x2;
    let x5 = x3 * x2;
    let x7 = x5 * x2;
    let x9 = x7 * x2;
    let x11 = x9 * x2;
    x - x3 / 6.0 + x5 / 120.0 - x7 / 5040.0 + x9 / 362_880.0 - x11 / 39_916_800.0
}

/// Generates a deterministic Single-Layer Advanced-Movement (or legacy 3-tier) plot setup plan
/// for `69`, `68`, `66`, `60`, or `56` Large/Medium/Small plots inside one Large Area spell ring.
pub fn build_garden_circle_plan(req: &GardenCirclePlanRequest) -> GardenCirclePlan {
    let spec = req.crop.into_spec();
    if let Some(detected_prompt) = contains_crown_prompt(req.active_ui_prompt_text.as_deref()) {
        return GardenCirclePlan {
            blocked_by_crown_guard: true,
            preset: req.preset,
            method: req.method,
            seed_name: spec.seed_name,
            target_plot_count: 0,
            single_layer_flat_z: req.center.2,
            leaves_center_target_open: req.preset.leaves_center_target_open(),
            center_target_item: None,
            canary_plot_position: None,
            effective_max_radius: 0.0,
            spell_reach_radius: req.large_aoe_radius,
            total_till_energy: 0,
            total_plant_energy: 0,
            replant_energy_tax: 0,
            housing_spaces_per_circle: 0,
            total_housing_spaces_used: 0,
            fits_outdoor_item_cap: true,
            prefers_plant_all: req.gardening_rank >= 15,
            prefers_48h_large_area_spells: true,
            triangle_shared_likes_center: None,
            estimated_energy_cycles: 0,
            slots: Vec::new(),
            steps: vec![GardenCircleSetupStep::AbortCrownPrompt {
                dismiss_key: "ESCAPE".to_string(),
                detected_prompt: detected_prompt.clone(),
            }],
            rationale: format!(
                "Crown Shop prompt '{}' blocked with ESCAPE",
                detected_prompt
            ),
        };
    }

    let ring_counts = req.preset.ring_counts();
    let max_radius = req.preset.effective_outer_radius(req.large_aoe_radius);
    let non_zero_rings = ring_counts.iter().skip(1).count().max(1);
    let base_ring_gap = if req.preset.leaves_center_target_open() {
        (max_radius - 1.5) / (non_zero_rings as f64)
    } else {
        max_radius / (non_zero_rings as f64)
    };

    let mut steps = Vec::new();
    if req.method == GardenBuildMethod::SingleLayerAdvancedMovement {
        steps.push(GardenCircleSetupStep::EnableAdvancedMovement {
            flat_layer_z: req.center.2,
            clicks_at_max_sensitivity: req.advanced_movement_clicks.max(4),
        });
    }
    if req.place_entry_teleporter {
        steps.push(GardenCircleSetupStep::PlaceEntryTeleporterPad {
            teleporter_name: "House Teleporter".to_string(),
            from_spawn: req.teleporter_spawn_pos,
            to_casting_tile: req.casting_tile_pos,
        });
    }
    if req.place_support_rug {
        steps.push(GardenCircleSetupStep::PlaceSupportRug {
            rug_name: req.support_rug_name.clone(),
            position: req.center,
        });
        if req.float_king_parsley_rug_z_only {
            steps.push(GardenCircleSetupStep::FloatLikeRugZAxisOnly {
                rug_name: req.support_rug_name.clone(),
                z_delta: 2.5,
            });
        }
    }

    let leaves_center = req.preset.leaves_center_target_open();
    let center_item = if leaves_center && !req.center_target_item.trim().is_empty() {
        steps.push(GardenCircleSetupStep::PlaceCenterTargetAnchor {
            item_name: req.center_target_item.clone(),
            position: req.center,
        });
        Some(req.center_target_item.clone())
    } else {
        None
    };

    let mut slots = Vec::with_capacity(req.preset.plot_count());
    let mut slot_index = 0usize;
    let mut observed_max_radius = 0.0f64;
    let mut canary_pos: Option<(f64, f64, f64)> = None;

    for (ring_index, &count) in ring_counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let radius = if ring_index == 0 {
            0.0
        } else if req.preset.leaves_center_target_open() {
            3.8 + ((ring_index - 1) as f64)
                * ((max_radius - 3.8) / ((non_zero_rings - 1).max(1) as f64))
        } else {
            (ring_index as f64) * base_ring_gap
        };

        let layer_z_offset = match req.method {
            GardenBuildMethod::SingleLayerAdvancedMovement => 0.0,
            GardenBuildMethod::LegacyThreeLayerStack => ((ring_index % 3) as f64 - 1.0) * 2.5,
        };

        for k in 0..count {
            let angle_rad = (k as f64) * (2.0 * core::f64::consts::PI) / (count as f64);
            let (sin_a, cos_a) = sin_cos_f64(angle_rad);
            let px = req.center.0 + radius * cos_a;
            let py = req.center.1 + radius * sin_a;
            let pz = req.center.2 + layer_z_offset;
            let dist = sqrt_f64(
                (px - req.center.0) * (px - req.center.0)
                    + (py - req.center.1) * (py - req.center.1)
                    + (pz - req.center.2) * (pz - req.center.2),
            );
            if dist > observed_max_radius {
                observed_max_radius = dist;
            }
            let is_canary = slot_index == 0;
            if is_canary {
                canary_pos = Some((px, py, pz));
            }
            let angle_deg = (k as f64) * (360.0 / (count as f64));
            slots.push(GardenCirclePlotSlot {
                slot_index,
                ring_index,
                position: (px, py, pz),
                radius_from_center: dist,
                angle_deg,
                plot_size: spec.required_plot_size,
                requires_enchanted: spec.requires_enchanted,
                is_canary_plot: is_canary,
            });
            steps.push(GardenCircleSetupStep::TillOverlappedPlot {
                slot_index,
                ring_index,
                position: (px, py, pz),
                plot_size: spec.required_plot_size,
                requires_enchanted: spec.requires_enchanted,
            });
            slot_index += 1;
        }
    }

    // Remove Low Square Table / temporary rug BEFORE planting seeds so it is never locked underneath!
    if req.place_support_rug && req.remove_support_rug_before_planting {
        steps.push(GardenCircleSetupStep::RemoveSupportBeforePlanting {
            rug_name: req.support_rug_name.clone(),
        });
    }

    let mut like_idx = 0usize;
    for like_name in &spec.known_likes {
        if center_item
            .as_ref()
            .map_or(false, |c| c.eq_ignore_ascii_case(like_name))
        {
            continue;
        }
        if like_name.eq_ignore_ascii_case("Pixie") {
            continue;
        }
        let tuck_angle = (like_idx as f64) * (core::f64::consts::PI / 3.0);
        let (sin_a, cos_a) = sin_cos_f64(tuck_angle);
        let tucked_under =
            req.method == GardenBuildMethod::SingleLayerAdvancedMovement && like_idx == 0;
        let like_pos = if tucked_under {
            (
                req.center.0 + 1.5 * cos_a,
                req.center.1 + 1.5 * sin_a,
                req.center.2 - 0.4,
            )
        } else {
            let perimeter_r = max_radius + 3.0;
            (
                req.center.0 + perimeter_r * cos_a,
                req.center.1 + perimeter_r * sin_a,
                req.center.2,
            )
        };
        steps.push(GardenCircleSetupStep::TuckLikeBooster {
            item_name: like_name.clone(),
            position: like_pos,
            tucked_underneath: tucked_under,
        });
        like_idx += 1;
    }

    let till_cost_per_plot = if spec.requires_enchanted { 3 } else { 1 };
    let total_till_energy = (slots.len() as u32).saturating_mul(till_cost_per_plot);
    let total_plant_energy = (slots.len() as u32).saturating_mul(spec.plant_energy_cost);
    let replant_energy_tax = (slots.len() as u32).saturating_mul(2);
    let prefers_plant_all = req.gardening_rank >= 15;
    if prefers_plant_all {
        steps.push(GardenCircleSetupStep::CastPlantAll {
            seed_name: spec.seed_name.clone(),
            plot_count: slots.len(),
            energy_cost: total_plant_energy,
        });
    }

    let circle_count = req.planned_circle_count.clamp(1, 3) as u32;
    let housing_spaces_per_circle = (slots.len() as u32).saturating_mul(2);
    let total_housing_spaces_used = housing_spaces_per_circle.saturating_mul(circle_count);
    let fits_outdoor_item_cap = total_housing_spaces_used <= req.outdoor_item_cap;
    let triangle_shared_likes_center =
        (circle_count == 3).then_some((req.center.0 + 30.0, req.center.1, req.center.2 + 2.5));

    let usable_per_cycle = req
        .max_energy
        .saturating_sub(req.min_energy_reserve)
        .max(10);
    let estimated_energy_cycles =
        (total_till_energy + total_plant_energy).div_ceil(usable_per_cycle);

    GardenCirclePlan {
        blocked_by_crown_guard: false,
        preset: req.preset,
        method: req.method,
        seed_name: spec.seed_name.clone(),
        target_plot_count: slots.len(),
        single_layer_flat_z: req.center.2,
        leaves_center_target_open: leaves_center,
        center_target_item: center_item,
        canary_plot_position: canary_pos,
        effective_max_radius: observed_max_radius,
        spell_reach_radius: req.large_aoe_radius,
        total_till_energy,
        total_plant_energy,
        replant_energy_tax,
        housing_spaces_per_circle,
        total_housing_spaces_used,
        fits_outdoor_item_cap,
        prefers_plant_all,
        prefers_48h_large_area_spells: true,
        triangle_shared_likes_center,
        estimated_energy_cycles,
        slots,
        steps,
        rationale: format!(
            "Built {:?} ({} plots of '{}' via {:?}, {} circle(s) = {}/{} outdoor spaces) inside {:.1}u/{:.1}u Large Area radius",
            req.preset,
            slot_index,
            spec.seed_name,
            req.method,
            circle_count,
            total_housing_spaces_used,
            req.outdoor_item_cap,
            observed_max_radius,
            req.large_aoe_radius
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reality: the default request's energy reserve is the W101 pack's gardening reserve.
    #[test]
    fn default_request_reads_its_energy_reserve_from_the_pack() {
        let garden = crate::gardening_session_orchestrator::PACK_GARDEN_BAZAAR_CATALOG;
        assert_eq!(
            f64::from(GardenCirclePlanRequest::default().min_energy_reserve),
            maelstrom_core::policy_tables::PackPolicy::parse(garden, "/gardening_policy")
                .expect("pack parses")
                .number("min_energy_reserve")
                .expect("pack key")
        );
    }

    #[test]
    fn test_all_presets_generate_exact_single_layer_counts_and_center_target_invariants() {
        for preset in [
            GardenCirclePreset::Max69SingleLayer,
            GardenCirclePreset::CenterTarget68,
            GardenCirclePreset::Symmetric66,
            GardenCirclePreset::Margin60,
            GardenCirclePreset::Compact56,
        ] {
            let plan = build_garden_circle_plan(&GardenCirclePlanRequest {
                preset,
                crop: GardenCropPreset::UltraKingParsley,
                center: (10.0, 20.0, 5.0),
                ..Default::default()
            });
            assert!(!plan.blocked_by_crown_guard);
            assert_eq!(plan.target_plot_count, preset.plot_count());
            assert_eq!(plan.slots.len(), preset.plot_count());
            assert!(plan.effective_max_radius < plan.spell_reach_radius);
            assert!(plan.slots.iter().all(|s| (s.position.2 - 5.0).abs() < 1e-6));

            if preset.leaves_center_target_open() {
                assert_eq!(plan.center_target_item.as_deref(), Some("Garden Gnome"));
                assert!(
                    plan.slots.iter().all(|s| s.radius_from_center >= 3.0),
                    "expected dead-center clear of plots for {preset:?}"
                );
            } else {
                assert!(plan.center_target_item.is_none());
                assert!(plan.slots.iter().any(|s| s.radius_from_center == 0.0));
            }
        }
    }

    #[test]
    fn test_garden_circle_blocks_crown_shop_prompts() {
        let blocked = build_garden_circle_plan(&GardenCirclePlanRequest {
            active_ui_prompt_text: Some("Buy Enchanted Soil Plot for 50 Crowns?".to_string()),
            ..Default::default()
        });
        assert!(blocked.blocked_by_crown_guard);
        assert_eq!(blocked.target_plot_count, 0);
        assert!(matches!(
            blocked.steps.first(),
            Some(GardenCircleSetupStep::AbortCrownPrompt { dismiss_key, .. }) if dismiss_key == "ESCAPE"
        ));
    }
}
