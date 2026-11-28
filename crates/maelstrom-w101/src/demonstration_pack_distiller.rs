//! `demonstration_pack_distiller`: Converts recorded human walkthrough demonstrations
//! (`DemonstrationTrace` / `WalkthroughSample[]`) into:
//! 1. `CorridorGrade::Repeatable` Tier-1 `PackSpatialAnchor`s (with multi-point `corridor_waypoints`)
//!    and inter-zone `ZonePortalLink`s inside `WorldTopologyPack` (`world_topology.json`).
//! 2. Playable `SpellbookCard` routines via `AutoCardSynthesizer::synthesize_cards`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

use crate::autonomous_game_engine::VisualReflexInput;
use crate::player_mimicry_card_synthesizer::{AutoCardSynthesizer, DemonstrationTrace};
use crate::spellbook_controller_schema::SpellbookCard;
use crate::world_topology_pack::{
    norm_token, CorridorGrade, PackSpatialAnchor, WorldTopologyPack, ZoneDescriptor,
    ZonePortalLink, ZoneTransitionKind,
};

/// Ergonomic walkthrough sample recorded during a live human teaching run.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WalkthroughSample {
    pub timestamp_ms: f64,
    pub zone: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw_rad: f64,
    /// Optional key token (`"W"`, `"X"`, etc.).
    pub key: Option<String>,
    pub release: bool,
    pub prompt_text: Option<String>,
    pub is_sigil: bool,
}

/// Request payload for `learn.distill-demonstration`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DemonstrationDistillRequest {
    pub session_name: String,
    pub samples: Vec<WalkthroughSample>,
    pub raw_trace: Option<DemonstrationTrace>,
}

/// Distilled artifacts returned by `distill_demonstration`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DemonstrationDistillOutcome {
    pub session_name: String,
    pub anchors_distilled: usize,
    pub portal_links_distilled: usize,
    pub synthesized_cards: Vec<SpellbookCard>,
    pub updated_topology_pack: WorldTopologyPack,
}

/// Distills a recorded demonstration into `overlay_pack` and synthesizes reusable `SpellbookCard`s.
pub fn distill_demonstration(
    mut overlay_pack: WorldTopologyPack,
    req: &DemonstrationDistillRequest,
) -> DemonstrationDistillOutcome {
    let session_name = if req.session_name.trim().is_empty() {
        "TaughtWalkthrough".to_string()
    } else {
        req.session_name.trim().to_string()
    };

    let mut trace = req
        .raw_trace
        .clone()
        .unwrap_or_else(|| DemonstrationTrace::new(&session_name));

    let mut anchors_added = 0usize;
    let mut links_added = 0usize;

    if !req.samples.is_empty() {
        let mut active_corridor: Vec<(f64, f64, f64)> = Vec::new();
        let mut prev_zone: Option<String> = None;
        let mut last_pose_in_zone: (f64, f64, f64) = (0.0, 0.0, 0.0);
        let mut last_prompt_in_zone: Option<String> = None;

        for s in &req.samples {
            let canonical_zone = resolve_or_register_zone(&mut overlay_pack, &s.zone);

            // Detect inter-zone transition (`prev_zone -> canonical_zone`)!
            if let Some(ref pz) = prev_zone {
                if pz != &canonical_zone {
                    let kind = if last_prompt_in_zone.is_some() {
                        ZoneTransitionKind::TransportNpc
                    } else {
                        ZoneTransitionKind::WalkGate
                    };
                    upsert_portal_link(
                        &mut overlay_pack,
                        ZonePortalLink {
                            from_zone: pz.clone(),
                            to_zone: canonical_zone.clone(),
                            transition_kind: kind,
                            portal_coords: Some(last_pose_in_zone),
                            sidewalk_approach: active_corridor.clone(),
                            required_prompt: last_prompt_in_zone.clone(),
                            cost: 8.0,
                            bidirectional: true,
                        },
                    );
                    links_added += 1;
                    active_corridor.clear();
                    last_prompt_in_zone = None;
                }
            }

            prev_zone = Some(canonical_zone.clone());
            last_pose_in_zone = (s.x, s.y, s.z);
            if s.prompt_text.as_ref().is_some_and(|p| !p.trim().is_empty()) {
                last_prompt_in_zone = s.prompt_text.clone();
            }

            let mut visual = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
            if let Some(ref ptxt) = s.prompt_text {
                if !ptxt.trim().is_empty() {
                    visual = visual.with_prompt_text(ptxt.trim());
                }
            }

            if let Some(ref key_str) = s.key {
                let upper = key_str.trim().to_ascii_uppercase();
                let key_code = match upper.as_str() {
                    "W" => Some(0x57u32),
                    "X" => Some(0x58u32),
                    "SPACE" => Some(0x20u32),
                    _ => None,
                };
                if let Some(code) = key_code {
                    let ev = if s.release {
                        InputEvent::KeyUp { key_code: code }
                    } else {
                        InputEvent::KeyDown { key_code: code }
                    };
                    trace.record(
                        s.timestamp_ms,
                        ev,
                        visual,
                        Some(Pose2D {
                            x: s.x,
                            y: s.y,
                            yaw_rad: s.yaw_rad,
                        }),
                        &canonical_zone,
                    );

                    // Record intermediate W-release waypoints along the corridor
                    if code == 0x57 && s.release {
                        let should_push = active_corridor.last().map_or(true, |&(lx, ly, _)| {
                            let dx = s.x - lx;
                            let dy = s.y - ly;
                            (dx * dx + dy * dy) >= 100.0 // >= 10 world units spacing
                        });
                        if should_push {
                            active_corridor.push((s.x, s.y, s.z));
                        }
                    }

                    // Distill Repeatable Tier-1 spatial anchor on taught 'X' interaction!
                    if code == 0x58 && !s.release {
                        if let Some(ref raw_prompt) = s.prompt_text {
                            let clean_name = clean_prompt_entity_name(raw_prompt);
                            if !clean_name.is_empty() {
                                // Drop final corridor point if it duplicates the arrival coords
                                let mut corridor = active_corridor.clone();
                                if let Some(&(lx, ly, _)) = corridor.last() {
                                    let dx = s.x - lx;
                                    let dy = s.y - ly;
                                    if (dx * dx + dy * dy) < 225.0 {
                                        corridor.pop();
                                    }
                                }
                                let anchor = PackSpatialAnchor {
                                    anchor_id: format!(
                                        "taught.{}.{}",
                                        norm_token(&canonical_zone).to_ascii_lowercase(),
                                        norm_token(&clean_name).to_ascii_lowercase()
                                    ),
                                    name: clean_name.clone(),
                                    aliases: if clean_name != raw_prompt.trim() {
                                        alloc::vec![raw_prompt.trim().to_string()]
                                    } else {
                                        Vec::new()
                                    },
                                    zone: canonical_zone.clone(),
                                    x: s.x,
                                    y: s.y,
                                    z: s.z,
                                    is_npc: !s.is_sigil,
                                    is_sigil: s.is_sigil,
                                    required_prompt: Some(raw_prompt.trim().to_string()),
                                    corridor_waypoints: corridor,
                                    sidewalk_waypoints: Vec::new(),
                                    evidence_grade: CorridorGrade::Repeatable,
                                };
                                overlay_pack.upsert_distilled_anchor(anchor);
                                anchors_added += 1;
                                active_corridor.clear();
                            }
                        }
                    }
                }
            }
        }
    }

    let synthesized_cards = AutoCardSynthesizer::synthesize_cards(&trace);
    DemonstrationDistillOutcome {
        session_name,
        anchors_distilled: anchors_added,
        portal_links_distilled: links_added,
        synthesized_cards,
        updated_topology_pack: overlay_pack,
    }
}

fn resolve_or_register_zone(pack: &mut WorldTopologyPack, raw_zone: &str) -> String {
    let default_ref = WorldTopologyPack::w101_default();
    let resolved = default_ref.resolve_zone(raw_zone);
    if !pack.zones.iter().any(|z| z.zone_id == resolved) {
        if let Some(def_z) = default_ref.get_zone(&resolved) {
            pack.zones.push(def_z.clone());
        } else {
            pack.zones.push(ZoneDescriptor {
                zone_id: resolved.clone(),
                display_name: raw_zone.trim().to_string(),
                world: "Custom".to_string(),
                aliases: Vec::new(),
                is_safe_hub: false,
                has_sidewalks: true,
            });
        }
    }
    resolved
}

fn upsert_portal_link(pack: &mut WorldTopologyPack, link: ZonePortalLink) {
    if let Some(existing) = pack
        .links
        .iter_mut()
        .find(|l| l.from_zone == link.from_zone && l.to_zone == link.to_zone)
    {
        *existing = link;
    } else {
        pack.links.push(link);
    }
}

fn clean_prompt_entity_name(prompt: &str) -> String {
    let trimmed = prompt.trim();
    for prefix in ["Talk to ", "Enter ", "Examine ", "Use ", "Collect "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    trimmed.to_string()
}
