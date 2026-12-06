//! `navigation_conductor`: 3-Tier World Navigation Planner, Fast-Travel Detour Coordinator,
//! Epoch-Fenced Single-Leg Decomposer, Sidewalk/Pull Arbiter, and 3-Stage Stall Ladder.
//!
//! Bridges `ProgressionSupervisor` high-level goals (`NavigateAndInteract`, `EngageQuestMobs`,
//! `EnterSigilInstance`, `DivertToCommonsRefill`, `DivertToInventoryCleanup`, `TakeMilestoneDetour`)
//! with `WorldTopologyPack` (`world_topology.json`), Quest Helper compass bearings, opportunistic
//! world collectibles, Mark/Recall fast-travel bookmarks, and escalating geometry-snag recovery.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.navigation.conductor",
        inputs: &["goal-zone", "observed-nodes"],
        outputs: &["leg-requests", "stall-actions"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Intent, maelstrom_core::data_service::DataTopic::Actions],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::quest_objective_executor::MobEngagementPolicy;
use crate::world_topology_pack::{
    CorridorGrade, PackSpatialAnchor, WorldTopologyPack, ZoneTransitionKind,
};

/// Active intra-zone guidance tier selected for the current navigation leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuidanceTier {
    /// Tier 1: Certified / softcoded `(x, y, z)` corridor or sidewalk waypoints from `WorldTopologyPack`.
    Tier1CertifiedCorridor,
    /// Tier 2: Quest Helper compass arrow servo (`quest.guide_arrow_heading`) + local obstacle/mob deflection,
    /// automatically distilling the discovered anchor into `world_topology.json` upon arrival.
    Tier2QuestArrowServo,
    /// Tier 3: Bounded short-radius opportunistic collectible / `Find` item micro-detour.
    Tier3OpportunisticCollectible,
}

/// Fast-travel action kind coordinated with `ProgressionConductor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FastTravelActionKind {
    RecallToCommons,
    RecallToHome,
    RecallToMark,
}

/// Saved quest-zone return bookmark pushed before taking a maintenance/training detour.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DetourBookmark {
    pub origin_zone: String,
    pub origin_x: f64,
    pub origin_y: f64,
    pub origin_z: f64,
    pub mark_placed: bool,
    pub reason: String,
}

/// Observed opportunistic world node (reagent, wooden chest, or `Find` quest collectible).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedCollectibleNode {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub is_quest_find_target: bool,
}

/// Observed roaming hostile mob in the current street.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedStreetMob {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub threat_radius: f64,
}

/// Complete single-epoch navigation planning request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NavigationLegRequest {
    pub current_zone: String,
    pub current_x: f64,
    pub current_y: f64,
    pub current_z: f64,
    pub current_yaw_rad: f64,
    pub transition_epoch: u64,
    /// High-level goal zone (e.g. `"UNICORN_WAY"`, `"BAZAAR"`, `"AQUILA"`).
    pub goal_zone: String,
    /// Target NPC, boss sigil, mob name, or trainer alias.
    pub goal_target: String,
    /// True when the progression conductor is starting a maintenance/milestone detour away from questing.
    pub is_maintenance_detour: bool,
    /// True when returning from a completed maintenance/milestone detour back to the bookmarked quest zone.
    pub returning_from_detour: bool,
    pub active_bookmark: Option<DetourBookmark>,
    /// True when pursuing `DefeatCount` / `DefeatAndCollect` in the target zone.
    pub seek_combat_mobs: bool,
    pub vitals_safe: bool,
    pub mana_ratio: f64,
    pub commons_teleport_ready: bool,
    pub home_teleport_ready: bool,
    pub quest_arrow_active: bool,
    pub quest_arrow_heading_rad: Option<f64>,
    /// Displayed quest counter. Arrival requires a separate observation.
    #[serde(default)]
    pub quest_arrow_distance: Option<u32>,
    /// Vision candidate, clockwise from screen up, not a world heading.
    #[serde(default)]
    pub quest_arrow_screen_rad: Option<f64>,
    pub allow_opportunistic_collectibles: bool,
    pub nearby_collectibles: Vec<ObservedCollectibleNode>,
    pub nearby_mobs: Vec<ObservedStreetMob>,
    pub blocked_edges: Vec<(String, String)>,
    /// Consecutive geometry stalls experienced on the current leg (`0` = healthy).
    pub consecutive_stalls: u32,
}

impl Default for NavigationLegRequest {
    fn default() -> Self {
        Self {
            current_zone: "COMMONS".to_string(),
            current_x: 0.0,
            current_y: 0.0,
            current_z: 0.0,
            current_yaw_rad: 0.0,
            transition_epoch: 1,
            goal_zone: "COMMONS".to_string(),
            goal_target: String::new(),
            is_maintenance_detour: false,
            returning_from_detour: false,
            active_bookmark: None,
            seek_combat_mobs: false,
            vitals_safe: true,
            mana_ratio: 1.0,
            commons_teleport_ready: true,
            home_teleport_ready: true,
            quest_arrow_active: false,
            quest_arrow_heading_rad: None,
            quest_arrow_distance: None,
            quest_arrow_screen_rad: None,
            allow_opportunistic_collectibles: true,
            nearby_collectibles: Vec::new(),
            nearby_mobs: Vec::new(),
            blocked_edges: Vec::new(),
            consecutive_stalls: 0,
        }
    }
}

/// Escalating 3-stage stall recovery maneuver when snagged on geometry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StallRecoveryAction {
    /// Stage 1 (Stall #1): Angled reverse (`S`) + lateral turn (`A`/`D`) away from snag/hazard.
    Stage1ReverseAndTurn {
        reverse_ms: u32,
        turn_direction: String, // "Left" or "Right"
        turn_ms: u32,
    },
    /// Stage 2 (Stall #2): Lateral perpendicular sidestep waypoint (`+/- 28` world units) around obstacle.
    Stage2LateralBypassWaypoint {
        bypass_x: f64,
        bypass_y: f64,
        bypass_z: f64,
    },
    /// Stage 3 (Stall >= 3): Mark current edge `Blocked`, emit blocked corridor receipt, and fast-travel/replan.
    Stage3BlockEdgeAndReset {
        blocked_from: String,
        blocked_to: String,
        recommended_fast_travel: Option<FastTravelActionKind>,
    },
}

/// Empirical corridor telemetry receipt emitted after a leg succeeds or escalates to Stage 3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorridorEvidenceReceipt {
    pub zone: String,
    pub target: String,
    pub grade: CorridorGrade,
    pub stalls_observed: u32,
}

/// Concrete, epoch-fenced single-zone leg returned by `NavigationConductor::plan_next_leg`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlannedNavigationLeg {
    /// Place a Location Mark (if `place_mark_first`) and execute an instant fast-travel recall.
    ExecuteFastTravel {
        action: FastTravelActionKind,
        place_mark_first: bool,
        bookmark_to_push: Option<DetourBookmark>,
        expected_destination_zone: String,
        rationale: String,
    },
    /// Walk within `current_zone` to a single zone-transition portal, then wait for `TransitionEpoch + 1`.
    TransitToPortal {
        current_zone: String,
        next_zone: String,
        transition_kind: ZoneTransitionKind,
        guidance_tier: GuidanceTier,
        waypoints: Vec<(f64, f64, f64)>,
        required_prompt: Option<String>,
        engagement_policy: MobEngagementPolicy,
        remaining_zone_hops: usize,
        rationale: String,
    },
    /// Approach an NPC, trainer, vendor, landmark, or boss sigil inside the current zone.
    ApproachInZoneTarget {
        zone: String,
        target_name: String,
        guidance_tier: GuidanceTier,
        waypoints: Vec<(f64, f64, f64)>,
        required_prompt: Option<String>,
        is_sigil: bool,
        engagement_policy: MobEngagementPolicy,
        distill_anchor_on_arrival: bool,
        rationale: String,
    },
    /// Actively patrol/steer into matching street mobs for `DefeatCount` / `DefeatAndCollect`.
    SeekAndPullMobs {
        zone: String,
        target_mob: String,
        guidance_tier: GuidanceTier,
        waypoints: Vec<(f64, f64, f64)>,
        engagement_policy: MobEngagementPolicy,
        rationale: String,
    },
    /// Collect a nearby reagent, wooden chest, or `Find` quest item along the route.
    CollectOpportunisticNode {
        zone: String,
        label: String,
        guidance_tier: GuidanceTier,
        waypoint: (f64, f64, f64),
        rationale: String,
    },
    /// Execute a bounded 3-stage unstuck recovery step before resuming path tracking.
    ExecuteStallRecovery {
        zone: String,
        recovery: StallRecoveryAction,
        corridor_receipt: Option<CorridorEvidenceReceipt>,
        rationale: String,
    },
    /// Hold stationary when no valid path or arrow exists (fail closed, never blind-walk).
    HoldInPlace { zone: String, reason: String },
}

/// Stateless navigation & fast-travel planner backed by `WorldTopologyPack`.
pub struct NavigationConductor;

impl NavigationConductor {
    /// Plans the single next epoch-fenced navigation leg for `req` against `pack`.
    pub fn plan_next_leg(
        pack: &WorldTopologyPack,
        req: &NavigationLegRequest,
    ) -> PlannedNavigationLeg {
        let cur_zone = pack.resolve_zone(&req.current_zone);

        // 0. Check 3-Stage Escalating Stall Recovery Ladder first!
        if req.consecutive_stalls >= 3 {
            let blocked_target = if req.goal_target.is_empty() {
                pack.resolve_zone(&req.goal_zone)
            } else {
                req.goal_target.clone()
            };
            let fallback_ft = if req.active_bookmark.as_ref().is_some_and(|b| b.mark_placed) {
                Some(FastTravelActionKind::RecallToMark)
            } else if req.commons_teleport_ready {
                Some(FastTravelActionKind::RecallToCommons)
            } else if req.home_teleport_ready {
                Some(FastTravelActionKind::RecallToHome)
            } else {
                None
            };
            return PlannedNavigationLeg::ExecuteStallRecovery {
                zone: cur_zone.clone(),
                recovery: StallRecoveryAction::Stage3BlockEdgeAndReset {
                    blocked_from: cur_zone.clone(),
                    blocked_to: blocked_target.clone(),
                    recommended_fast_travel: fallback_ft,
                },
                corridor_receipt: Some(CorridorEvidenceReceipt {
                    zone: cur_zone,
                    target: blocked_target,
                    grade: CorridorGrade::Blocked,
                    stalls_observed: req.consecutive_stalls,
                }),
                rationale: format!(
                    "Stage-3 stall ladder triggered after {} consecutive snags -> blocking edge and resetting",
                    req.consecutive_stalls
                ),
            };
        } else if req.consecutive_stalls == 2 {
            let lateral_yaw = req.current_yaw_rad + core::f64::consts::FRAC_PI_2;
            let bx = req.current_x + 28.0 * cos_approx(lateral_yaw);
            let by = req.current_y + 28.0 * sin_approx(lateral_yaw);
            return PlannedNavigationLeg::ExecuteStallRecovery {
                zone: cur_zone,
                recovery: StallRecoveryAction::Stage2LateralBypassWaypoint {
                    bypass_x: bx,
                    bypass_y: by,
                    bypass_z: req.current_z,
                },
                corridor_receipt: None,
                rationale: "Stage-2 stall ladder: stepping 28u laterally around geometry obstacle"
                    .to_string(),
            };
        } else if req.consecutive_stalls == 1 {
            let turn_dir = choose_clearer_turn_side(req);
            return PlannedNavigationLeg::ExecuteStallRecovery {
                zone: cur_zone,
                recovery: StallRecoveryAction::Stage1ReverseAndTurn {
                    reverse_ms: 400,
                    turn_direction: turn_dir.to_string(),
                    turn_ms: 350,
                },
                corridor_receipt: None,
                rationale: format!(
                    "Stage-1 stall ladder: backing 400ms and turning {turn_dir} 350ms"
                ),
            };
        }

        // Resolve canonical destination zone first (checking anchor's home zone if goal_target is a known anchor/milestone!)
        let matched_anchor = pack.find_anchor(&req.goal_target, Some(&req.goal_zone));
        let dest_zone = if let Some(anchor) = matched_anchor {
            pack.resolve_zone(&anchor.zone)
        } else {
            pack.resolve_zone(&req.goal_zone)
        };

        // 1. Returning from a completed maintenance/training detour -> RecallToMark when our goal is back in the bookmarked zone!
        if req.returning_from_detour && cur_zone != dest_zone {
            if let Some(ref bm) = req.active_bookmark {
                let bm_zone = pack.resolve_zone(&bm.origin_zone);
                if bm.mark_placed && bm_zone == dest_zone && bm_zone != cur_zone {
                    return PlannedNavigationLeg::ExecuteFastTravel {
                        action: FastTravelActionKind::RecallToMark,
                        place_mark_first: false,
                        bookmark_to_push: None,
                        expected_destination_zone: bm_zone.clone(),
                        rationale: format!(
                            "Detour complete -> RecallToMark returning straight to {}",
                            bm_zone
                        ),
                    };
                }
            }
        }

        // 2. Evaluate Fast-Travel / Mark-Before-Detour shortcuts for multi-zone travel
        if cur_zone != dest_zone {
            let cur_to_dest = pack.shortest_zone_path(&cur_zone, &dest_zone, &req.blocked_edges);
            let cur_hops = cur_to_dest.as_ref().map(|(h, _)| h.len()).unwrap_or(99);

            // Check if RecallToMark jumps directly closer
            if let Some(ref bm) = req.active_bookmark {
                let bm_zone = pack.resolve_zone(&bm.origin_zone);
                if bm.mark_placed {
                    if let Some((mark_hops, _)) =
                        pack.shortest_zone_path(&bm_zone, &dest_zone, &req.blocked_edges)
                    {
                        if mark_hops.len() + 1 < cur_hops {
                            return PlannedNavigationLeg::ExecuteFastTravel {
                                action: FastTravelActionKind::RecallToMark,
                                place_mark_first: false,
                                bookmark_to_push: None,
                                expected_destination_zone: bm_zone.clone(),
                                rationale: format!(
                                    "RecallToMark shortcut reduces zone hops from {} to {}",
                                    cur_hops,
                                    mark_hops.len()
                                ),
                            };
                        }
                    }
                }
            }

            // Check if RecallToCommons saves >= 2 zone hops (or starts a maintenance detour from a deep street!)
            if req.commons_teleport_ready && cur_zone != "COMMONS" {
                if let Some((commons_hops, _)) =
                    pack.shortest_zone_path("COMMONS", &dest_zone, &req.blocked_edges)
                {
                    let saves_hops = commons_hops.len() + 1 < cur_hops;
                    let detour_from_field = req.is_maintenance_detour
                        && !pack.get_zone(&cur_zone).is_some_and(|z| z.is_safe_hub);
                    if saves_hops || detour_from_field {
                        let should_mark = req.is_maintenance_detour
                            && req.mana_ratio >= 0.10
                            && req.active_bookmark.is_none()
                            && !pack.get_zone(&cur_zone).is_some_and(|z| z.is_safe_hub);
                        let bookmark = if should_mark {
                            Some(DetourBookmark {
                                origin_zone: cur_zone.clone(),
                                origin_x: req.current_x,
                                origin_y: req.current_y,
                                origin_z: req.current_z,
                                mark_placed: true,
                                reason: format!("Pre-detour bookmark in {cur_zone}"),
                            })
                        } else {
                            None
                        };
                        return PlannedNavigationLeg::ExecuteFastTravel {
                            action: FastTravelActionKind::RecallToCommons,
                            place_mark_first: should_mark,
                            bookmark_to_push: bookmark,
                            expected_destination_zone: "COMMONS".to_string(),
                            rationale: format!(
                                "RecallToCommons fast-travel (mark_first={should_mark}) cuts hops {} -> {}",
                                cur_hops,
                                commons_hops.len()
                            ),
                        };
                    }
                }
            }

            // Epoch-fenced single-zone portal leg (`cur_zone -> next_hop.to_zone`)
            if let Some((hops, _)) = cur_to_dest {
                if let Some(first_hop) = hops.first() {
                    let use_sidewalk = !req.seek_combat_mobs || !req.vitals_safe;
                    let policy = MobEngagementPolicy::EvadeAll;
                    if let Some((px, py, pz)) = first_hop.portal_coords {
                        let mut pts = if use_sidewalk && !first_hop.sidewalk_approach.is_empty() {
                            first_hop.sidewalk_approach.clone()
                        } else {
                            Vec::new()
                        };
                        pts.push((px, py, pz));
                        return PlannedNavigationLeg::TransitToPortal {
                            current_zone: cur_zone,
                            next_zone: first_hop.to_zone.clone(),
                            transition_kind: first_hop.transition_kind,
                            guidance_tier: GuidanceTier::Tier1CertifiedCorridor,
                            waypoints: pts,
                            required_prompt: first_hop.required_prompt.clone(),
                            engagement_policy: policy,
                            remaining_zone_hops: hops.len(),
                            rationale: format!(
                                "Epoch-fenced Tier-1 portal leg -> {} ({} total hops remaining)",
                                first_hop.to_zone,
                                hops.len()
                            ),
                        };
                    } else if req.quest_arrow_active && req.quest_arrow_heading_rad.is_some() {
                        let step_pt =
                            compute_arrow_servo_waypoint(req, &MobEngagementPolicy::EvadeAll);
                        return PlannedNavigationLeg::TransitToPortal {
                            current_zone: cur_zone,
                            next_zone: first_hop.to_zone.clone(),
                            transition_kind: first_hop.transition_kind,
                            guidance_tier: GuidanceTier::Tier2QuestArrowServo,
                            waypoints: vec![step_pt],
                            required_prompt: first_hop.required_prompt.clone(),
                            engagement_policy: policy,
                            remaining_zone_hops: hops.len(),
                            rationale: format!(
                                "Tier-2 Quest Arrow servo toward unmapped portal -> {}",
                                first_hop.to_zone
                            ),
                        };
                    }
                }
            }

            // Unmapped inter-zone fallback: if Quest Helper arrow is active, follow it to the next zone gate!
            if req.quest_arrow_active && req.quest_arrow_heading_rad.is_some() {
                let step_pt = compute_arrow_servo_waypoint(req, &MobEngagementPolicy::EvadeAll);
                return PlannedNavigationLeg::TransitToPortal {
                    current_zone: cur_zone,
                    next_zone: dest_zone.clone(),
                    transition_kind: ZoneTransitionKind::WalkGate,
                    guidance_tier: GuidanceTier::Tier2QuestArrowServo,
                    waypoints: vec![step_pt],
                    required_prompt: None,
                    engagement_policy: MobEngagementPolicy::EvadeAll,
                    remaining_zone_hops: 1,
                    rationale: format!(
                        "Tier-2 Quest Arrow servo discovering route toward unmapped zone {dest_zone}"
                    ),
                };
            }

            return PlannedNavigationLeg::HoldInPlace {
                zone: cur_zone,
                reason: format!(
                    "No connected topology route or active quest arrow to '{dest_zone}'"
                ),
            };
        }

        // 3. Same-Zone Opportunistic Collectibles / `Find` Quest Items (Tier 3)
        if req.vitals_safe {
            if let Some(node) = req.nearby_collectibles.iter().find(|n| {
                let d = dist2d(req.current_x, req.current_y, n.x, n.y);
                n.is_quest_find_target || (req.allow_opportunistic_collectibles && d <= 85.0)
            }) {
                return PlannedNavigationLeg::CollectOpportunisticNode {
                    zone: cur_zone,
                    label: node.label.clone(),
                    guidance_tier: GuidanceTier::Tier3OpportunisticCollectible,
                    waypoint: (node.x, node.y, node.z),
                    rationale: format!(
                        "Tier-3 collectible intercept for '{}' (quest_find={})",
                        node.label, node.is_quest_find_target
                    ),
                };
            }
        }

        // 4. Same-Zone Active Mob Seeking (`DefeatCount` / `DefeatAndCollect`)
        if req.seek_combat_mobs && req.vitals_safe {
            let engagement = MobEngagementPolicy::EngageTargetMob {
                target_mob: req.goal_target.clone(),
                engagement_radius: 65.0,
            };
            // Prefer steering directly into an observed matching street mob!
            let target_needle = crate::world_topology_pack::norm_token(&req.goal_target);
            if let Some(mob) = req.nearby_mobs.iter().find(|m| {
                target_needle.is_empty()
                    || crate::world_topology_pack::norm_token(&m.name).contains(&target_needle)
            }) {
                return PlannedNavigationLeg::SeekAndPullMobs {
                    zone: cur_zone,
                    target_mob: req.goal_target.clone(),
                    guidance_tier: GuidanceTier::Tier1CertifiedCorridor,
                    waypoints: vec![(mob.x, mob.y, req.current_z)],
                    engagement_policy: engagement,
                    rationale: format!(
                        "Steering into observed street mob '{}' at ({:.0}, {:.0})",
                        mob.name, mob.x, mob.y
                    ),
                };
            }
            if let Some(anchor) = matched_anchor.filter(|a| is_certified_anchor(a)) {
                let mut pts = anchor.corridor_waypoints.clone();
                pts.push((anchor.x, anchor.y, anchor.z));
                return PlannedNavigationLeg::SeekAndPullMobs {
                    zone: cur_zone,
                    target_mob: req.goal_target.clone(),
                    guidance_tier: GuidanceTier::Tier1CertifiedCorridor,
                    waypoints: pts,
                    engagement_policy: engagement,
                    rationale: format!("Tier-1 patrol lane approach for mob '{}'", req.goal_target),
                };
            }
            if req.quest_arrow_active && req.quest_arrow_heading_rad.is_some() {
                let step_pt = compute_arrow_servo_waypoint(req, &engagement);
                return PlannedNavigationLeg::SeekAndPullMobs {
                    zone: cur_zone,
                    target_mob: req.goal_target.clone(),
                    guidance_tier: GuidanceTier::Tier2QuestArrowServo,
                    waypoints: vec![step_pt],
                    engagement_policy: engagement,
                    rationale: format!(
                        "Tier-2 Quest Arrow servo seeking mob '{}'",
                        req.goal_target
                    ),
                };
            }
        }

        // 5. Same-Zone NPC / Sigil / Landmark Approach (Tier 1 Certified vs. Tier 2 Arrow + Auto-Distill)
        let has_sidewalks = pack.get_zone(&cur_zone).is_some_and(|z| z.has_sidewalks);
        if let Some(anchor) = matched_anchor.filter(|a| is_certified_anchor(a)) {
            let mut waypoints = if has_sidewalks && !anchor.sidewalk_waypoints.is_empty() {
                anchor.sidewalk_waypoints.clone()
            } else {
                anchor.corridor_waypoints.clone()
            };
            waypoints.push((anchor.x, anchor.y, anchor.z));
            return PlannedNavigationLeg::ApproachInZoneTarget {
                zone: cur_zone,
                target_name: anchor.name.clone(),
                guidance_tier: GuidanceTier::Tier1CertifiedCorridor,
                waypoints,
                required_prompt: anchor.required_prompt.clone(),
                is_sigil: anchor.is_sigil,
                engagement_policy: MobEngagementPolicy::EvadeAll,
                distill_anchor_on_arrival: false,
                rationale: format!(
                    "Tier-1 {} approach to '{}' (sidewalk={has_sidewalks})",
                    if anchor.is_sigil { "sigil" } else { "anchor" },
                    anchor.name
                ),
            };
        }

        if req.quest_arrow_active && req.quest_arrow_heading_rad.is_some() {
            let step_pt = compute_arrow_servo_waypoint(req, &MobEngagementPolicy::EvadeAll);
            return PlannedNavigationLeg::ApproachInZoneTarget {
                zone: cur_zone,
                target_name: req.goal_target.clone(),
                guidance_tier: GuidanceTier::Tier2QuestArrowServo,
                waypoints: vec![step_pt],
                required_prompt: if req.goal_target.is_empty() {
                    None
                } else {
                    Some(req.goal_target.clone())
                },
                is_sigil: false,
                engagement_policy: MobEngagementPolicy::EvadeAll,
                distill_anchor_on_arrival: !req.goal_target.is_empty(),
                rationale: format!(
                    "Tier-2 Quest Arrow servo toward unmapped '{}' (will auto-distill anchor on arrival)",
                    req.goal_target
                ),
            };
        }

        PlannedNavigationLeg::HoldInPlace {
            zone: cur_zone,
            reason: format!(
                "Target '{}' is unmapped in current zone and Quest Helper arrow is inactive",
                req.goal_target
            ),
        }
    }

    /// Synthesizes a `PackSpatialAnchor` upon verified arrival at an unmapped Tier-2 target
    /// so the game pack permanently learns the NPC/sigil coordinates!
    pub fn distill_arrived_anchor(
        zone: &str,
        target_name: &str,
        x: f64,
        y: f64,
        z: f64,
        observed_prompt: Option<&str>,
        is_sigil: bool,
    ) -> PackSpatialAnchor {
        let stem = crate::world_topology_pack::norm_token(target_name);
        PackSpatialAnchor {
            anchor_id: format!("distilled.{stem}"),
            name: target_name.to_string(),
            aliases: Vec::new(),
            zone: zone.to_string(),
            x,
            y,
            z,
            is_npc: !is_sigil,
            is_sigil,
            required_prompt: observed_prompt.map(|s| s.to_string()),
            corridor_waypoints: Vec::new(),
            sidewalk_waypoints: Vec::new(),
            evidence_grade: CorridorGrade::Candidate,
        }
    }
}

fn compute_arrow_servo_waypoint(
    req: &NavigationLegRequest,
    policy: &MobEngagementPolicy,
) -> (f64, f64, f64) {
    let base_heading = req.quest_arrow_heading_rad.unwrap_or(req.current_yaw_rad);
    let mut vx = cos_approx(base_heading);
    let mut vy = sin_approx(base_heading);

    // Blend repulsive force away from roaming street mobs when EvadeAll is active
    if matches!(policy, MobEngagementPolicy::EvadeAll) {
        for mob in &req.nearby_mobs {
            let dx = req.current_x - mob.x;
            let dy = req.current_y - mob.y;
            let dist = dist2d(req.current_x, req.current_y, mob.x, mob.y).max(1.0);
            let safe_r = (mob.threat_radius.max(45.0)) + 30.0;
            if dist < safe_r {
                let weight = ((safe_r - dist) / safe_r) * 1.35;
                vx += (dx / dist) * weight;
                vy += (dy / dist) * weight;
            }
        }
    }

    let norm = sqrt_approx(vx * vx + vy * vy).max(1e-6);
    let step_dist = 60.0;
    (
        req.current_x + (vx / norm) * step_dist,
        req.current_y + (vy / norm) * step_dist,
        req.current_z,
    )
}

fn choose_clearer_turn_side(req: &NavigationLegRequest) -> &'static str {
    let hx = cos_approx(req.current_yaw_rad);
    let hy = sin_approx(req.current_yaw_rad);
    let mut left_threat = 0.0;
    let mut right_threat = 0.0;
    for mob in &req.nearby_mobs {
        let dx = mob.x - req.current_x;
        let dy = mob.y - req.current_y;
        let cross = hx * dy - hy * dx;
        if cross >= 0.0 {
            left_threat += 1.0;
        } else {
            right_threat += 1.0;
        }
    }
    if left_threat > right_threat {
        "Right"
    } else {
        "Left"
    }
}

fn dist2d(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    sqrt_approx(dx * dx + dy * dy)
}

#[cfg(feature = "std")]
fn sqrt_approx(v: f64) -> f64 {
    v.max(0.0).sqrt()
}

#[cfg(not(feature = "std"))]
fn sqrt_approx(v: f64) -> f64 {
    if v <= 0.0 {
        return 0.0;
    }
    let mut g = v * 0.5 + 0.5;
    for _ in 0..8 {
        g = 0.5 * (g + v / g);
    }
    g
}

#[cfg(feature = "std")]
fn cos_approx(rad: f64) -> f64 {
    rad.cos()
}

#[cfg(not(feature = "std"))]
fn cos_approx(rad: f64) -> f64 {
    let pi = core::f64::consts::PI;
    let two_pi = 2.0 * pi;
    let mut x = rad % two_pi;
    if x > pi {
        x -= two_pi;
    } else if x < -pi {
        x += two_pi;
    }
    let x2 = x * x;
    1.0 - x2 * 0.5 + (x2 * x2) / 24.0 - (x2 * x2 * x2) / 720.0
}

#[cfg(feature = "std")]
fn sin_approx(rad: f64) -> f64 {
    rad.sin()
}

#[cfg(not(feature = "std"))]
fn sin_approx(rad: f64) -> f64 {
    cos_approx(rad - core::f64::consts::FRAC_PI_2)
}

fn is_certified_anchor(anchor: &crate::world_topology_pack::PackSpatialAnchor) -> bool {
    anchor.evidence_grade != CorridorGrade::Blocked
        && (anchor.x.abs() > 1e-3 || anchor.y.abs() > 1e-3 || anchor.z.abs() > 1e-3)
}

#[cfg(test)]
mod placeholder_anchor_tests {
    use super::*;

    #[test]
    fn candidate_zero_anchor_never_emits_tier1_certified() {
        let pack = WorldTopologyPack::w101_default();
        let req = NavigationLegRequest {
            current_zone: "POLARIS_THE_BASSTILLE".to_string(),
            goal_zone: "POLARIS_THE_BASSTILLE".to_string(),
            goal_target: "Cell Block A".to_string(),
            current_x: 100.0,
            current_y: 100.0,
            current_z: 0.0,
            current_yaw_rad: 0.0,
            quest_arrow_active: true,
            quest_arrow_heading_rad: Some(0.5),
            ..Default::default()
        };
        let leg = NavigationConductor::plan_next_leg(&pack, &req);
        match leg {
            PlannedNavigationLeg::ApproachInZoneTarget { guidance_tier, .. } => {
                assert_ne!(guidance_tier, GuidanceTier::Tier1CertifiedCorridor);
                assert_eq!(guidance_tier, GuidanceTier::Tier2QuestArrowServo);
            }
            other => {
                panic!("expected ApproachInZoneTarget with Tier2QuestArrowServo, got {other:?}")
            }
        }
    }
}
