//! `quest_route_synthesizer`: Multi-zone topological routing and waypoint generation for active quests.
//!
//! Bridges `W101QuestFact` (epistemic facts parsed from HUD/dialogue), `SpatialAnchor` (manifold coordinates),
//! and GOAP action planning (`build_wizard_city_starter_repertoire`) to synthesize concrete physical navigation
//! waypoint sequences (`Vec<Vec2D>`) executed by `AutonomousGameEngine` and `NavigationSessionOrchestrator`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::costmap::Vec2D;
use maelstrom_core::goap::{GoapPlanner, WorldState};
use maelstrom_core::steering::Pose2D;

use crate::quest_domain::{
    build_wizard_city_starter_repertoire, find_spatial_anchor, find_zone_portal_anchor,
    resolve_canonical_zone, KEY_ZONE,
};
use crate::quest_interpreter::{QuestArchetype, W101QuestFact};
use crate::teleport_gatekeeper::{TeleportDecision, TeleportGatekeeper, TeleportType};

/// Concrete physical navigation plan synthesized for an active quest objective.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestRoute {
    /// Target quest fact being pursued.
    pub quest_fact: W101QuestFact,
    /// Origin starting zone.
    pub starting_zone: String,
    /// Destination zone where the objective resides.
    pub destination_zone: String,
    /// Target spatial anchor resolved for the objective.
    pub target_anchor_name: String,
    /// Exact target coordinates `(x, y, z)`.
    pub target_coordinates: (f64, f64, f64),
    /// Sequence of intermediate zone transition actions planned by GOAP (empty if in the same zone).
    pub zone_hops: Vec<String>,
    /// Physical 2D waypoint sequence guiding the character to the destination.
    pub waypoints: Vec<Vec2D>,
    /// Estimated topological traversal cost.
    pub total_cost: f64,
}

/// Synthesizes optimal multi-zone paths and generates physical navigation waypoints for quest objectives.
#[derive(Debug, Clone)]
pub struct QuestRouteSynthesizer {
    planner: GoapPlanner,
}

impl Default for QuestRouteSynthesizer {
    fn default() -> Self {
        Self::new()
    }
}

impl QuestRouteSynthesizer {
    /// Creates a new `QuestRouteSynthesizer` with standard GOAP planning horizon.
    pub fn new() -> Self {
        Self {
            planner: GoapPlanner::new(64),
        }
    }

    /// Synthesizes a concrete multi-zone or intra-zone navigation route toward the given quest fact.
    pub fn plan_route(
        &self,
        fact: &W101QuestFact,
        current_zone: &str,
        current_pose: Option<&Pose2D>,
    ) -> Result<QuestRoute, String> {
        if fact.archetype == QuestArchetype::UnresolvedInteraction {
            return Err(format!(
                "Awaiting interaction evidence for '{}'",
                fact.quest_title
            ));
        }
        let target = fact.world_target();
        let anchor = find_spatial_anchor(target)
            .ok_or_else(|| format!("Unknown quest target anchor '{target}'"))?;

        let start_zone = resolve_canonical_zone(current_zone);
        let dest_zone = anchor.zone;
        let mut waypoints = Vec::new();
        let mut zone_hops = Vec::new();
        let mut total_cost = 0.0;

        if start_zone.eq_ignore_ascii_case(dest_zone) {
            // Intra-zone: Direct path to target anchor
            waypoints.push(Vec2D::new(anchor.x, anchor.y));
            if let Some(pose) = current_pose {
                total_cost =
                    ((anchor.x - pose.x).powi(2) + (anchor.y - pose.y).powi(2)).sqrt() * 0.05;
            } else {
                total_cost = 5.0;
            }
        } else {
            // Inter-zone: Invoke GOAP to plan shortest topological zone sequence
            let mut start_state = WorldState::new();
            start_state.set(KEY_ZONE, start_zone);

            let mut goal_state = WorldState::new();
            goal_state.set(KEY_ZONE, dest_zone);

            let repertoire = build_wizard_city_starter_repertoire();
            let plan = self
                .planner
                .plan(&start_state, &goal_state, &repertoire)
                .ok_or_else(|| {
                    format!(
                        "No connected zone route found from '{}' to '{}'",
                        start_zone, dest_zone
                    )
                })?;

            for action in plan {
                zone_hops.push(action.name.clone());
                total_cost += action.cost;

                // Resolve portal door waypoint for the zone transition
                if let Some(portal) = find_zone_portal_anchor(&action.name) {
                    waypoints.push(Vec2D::new(portal.x, portal.y));
                }
            }

            // Final destination waypoint is the target anchor
            waypoints.push(Vec2D::new(anchor.x, anchor.y));
        }

        Ok(QuestRoute {
            quest_fact: fact.clone(),
            starting_zone: start_zone.to_string(),
            destination_zone: dest_zone.to_string(),
            target_anchor_name: anchor.name.to_string(),
            target_coordinates: (anchor.x, anchor.y, anchor.z),
            zone_hops,
            waypoints,
            total_cost,
        })
    }

    /// Synthesizes a quest route, evaluating whether fast-travel (Mark Recall, Commons Recall, or Dorm Recall)
    /// provides topological shortcut savings over full gate-to-gate walking.
    pub fn plan_route_with_fast_travel(
        &self,
        fact: &W101QuestFact,
        current_zone: &str,
        current_pose: Option<&Pose2D>,
        teleport_gatekeeper: &TeleportGatekeeper,
        now_ms: f64,
        in_combat: bool,
    ) -> Result<(QuestRoute, TeleportDecision), String> {
        let base_route = self.plan_route(fact, current_zone, current_pose)?;

        let decision = teleport_gatekeeper.evaluate_fast_travel(
            now_ms,
            current_zone,
            &base_route.destination_zone,
            base_route.zone_hops.len(),
            in_combat,
        );

        match decision {
            TeleportDecision::ExecuteTeleport {
                teleport_type,
                ref target_zone,
                ref target_pose,
                ..
            } => {
                let mut optimized_route =
                    self.plan_route(fact, target_zone, target_pose.as_ref())?;
                let hop_tag = match teleport_type {
                    TeleportType::RecallToMark => "fast_travel_recall_to_mark",
                    TeleportType::RecallToCommons => "fast_travel_recall_to_commons",
                    TeleportType::RecallToDorm => "fast_travel_recall_to_dorm",
                };
                optimized_route.zone_hops.insert(0, hop_tag.to_string());
                optimized_route.starting_zone = current_zone.to_string();
                optimized_route.total_cost = 2.0 + optimized_route.total_cost;
                Ok((optimized_route, decision))
            }
            _ => Ok((base_route, TeleportDecision::None)),
        }
    }
}

/// Pre-defined canonical quest chain with an ordered sequence of quest steps (DAG).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestChain {
    pub chain_title: String,
    pub steps: Vec<W101QuestFact>,
    pub current_step_index: usize,
}

impl QuestChain {
    pub fn new(chain_title: impl Into<String>, steps: Vec<W101QuestFact>) -> Self {
        Self {
            chain_title: chain_title.into(),
            steps,
            current_step_index: 0,
        }
    }

    pub fn current_step(&self) -> Option<&W101QuestFact> {
        self.steps.get(self.current_step_index)
    }

    pub fn is_complete(&self) -> bool {
        self.current_step_index >= self.steps.len()
    }

    pub fn advance(&mut self) -> Option<&W101QuestFact> {
        if !self.is_complete() {
            self.current_step_index += 1;
        }
        self.current_step()
    }

    pub fn total_steps(&self) -> usize {
        self.steps.len()
    }
}

// ---------------------------------------------------------------------------
// Canonical Starter Quest Chains
// ---------------------------------------------------------------------------

/// Builds the canonical "The Lore of Magic" starter quest chain:
/// 1. Accept from Merle Ambrose in Headmaster's Office.
/// 2. Talk to Bartleby the Grandfather Tree in Ravenwood.
/// 3. Turn in to Merle Ambrose in Headmaster's Office.
pub fn lore_of_magic_chain() -> QuestChain {
    let s1 = W101QuestFact::parse_from_text(
        "The Lore of Magic",
        "Talk to Merle Ambrose in HeadmasterOffice",
        true,
        None,
    )
    .expect("Valid Ambrose accept fact");

    let s2 = W101QuestFact::parse_from_text(
        "The Lore of Magic",
        "Talk to Bartleby in Ravenwood",
        true,
        None,
    )
    .expect("Valid Bartleby talk fact");

    let s3 = W101QuestFact::parse_from_text(
        "The Lore of Magic",
        "Talk to Merle Ambrose in HeadmasterOffice",
        true,
        None,
    )
    .expect("Valid Ambrose turn-in fact");

    QuestChain::new("The Lore of Magic", vec![s1, s2, s3])
}

/// Builds the canonical "Enrollment" quest chain visiting Ravenwood school teachers:
/// Fire -> Ice -> Storm -> Myth -> Life -> Death -> Ambrose turn-in.
pub fn enrollment_chain() -> QuestChain {
    let teachers = [
        ("Professor Dalia Falmea", "Ravenwood"),
        ("Professor Lydia Greyrose", "Ravenwood"),
        ("Professor Halston Balestrom", "Ravenwood"),
        ("Professor Cyrus Drake", "Ravenwood"),
        ("Professor Moolinda Wu", "Ravenwood"),
        ("Malorn Ashthorn", "Ravenwood"),
        ("Merle Ambrose", "HeadmasterOffice"),
    ];

    let steps = teachers
        .iter()
        .map(|(npc, zone)| {
            W101QuestFact::parse_from_text(
                "Enrollment",
                &format!("Talk to {} in {}", npc, zone),
                true,
                None,
            )
            .expect("Valid enrollment step fact")
        })
        .collect();

    QuestChain::new("Enrollment", steps)
}

/// Builds the canonical "A Good Impression" quest chain:
/// 1. Talk to Mr. Lincoln in Golem Court.
/// 2. Turn in to Merle Ambrose in Headmaster's Office.
pub fn good_impression_chain() -> QuestChain {
    let s1 = W101QuestFact::parse_from_text(
        "A Good Impression",
        "Talk to Mr. Lincoln in Golem Court",
        true,
        None,
    )
    .expect("Valid Lincoln fact");

    let s2 = W101QuestFact::parse_from_text(
        "A Good Impression",
        "Talk to Merle Ambrose in HeadmasterOffice",
        true,
        None,
    )
    .expect("Valid Ambrose fact");

    QuestChain::new("A Good Impression", vec![s1, s2])
}

/// Builds the canonical "Unicorn Way" starter combat quest chain:
/// 1. Talk to Private O'Ryan in Unicorn Way.
/// 2. Defeat 3 Lost Souls in Unicorn Way.
/// 3. Talk to Private Stillson in Unicorn Way.
/// 4. Defeat 3 Skeletal Pirates in Unicorn Way.
/// 5. Talk to Lady Oriel in Unicorn Way.
pub fn unicorn_way_chain() -> QuestChain {
    let s1 = W101QuestFact::parse_from_text(
        "Unicorn Way",
        "Talk to Private O'Ryan in Unicorn Way",
        true,
        None,
    )
    .expect("Valid O'Ryan fact");

    let s2 = W101QuestFact::parse_from_text(
        "Unicorn Way",
        "Defeat 3 Lost Souls in Unicorn Way",
        true,
        None,
    )
    .expect("Valid Lost Souls defeat fact");

    let s3 = W101QuestFact::parse_from_text(
        "Unicorn Way",
        "Talk to Private Stillson in Unicorn Way",
        true,
        None,
    )
    .expect("Valid Stillson fact");

    let s4 = W101QuestFact::parse_from_text(
        "Unicorn Way",
        "Defeat 3 Skeletal Pirates in Unicorn Way",
        true,
        None,
    )
    .expect("Valid Skeletal Pirates defeat fact");

    let s5 = W101QuestFact::parse_from_text(
        "Unicorn Way",
        "Talk to Lady Oriel in Unicorn Way",
        true,
        None,
    )
    .expect("Valid Lady Oriel fact");

    QuestChain::new("Unicorn Way", vec![s1, s2, s3, s4, s5])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest_domain::*;

    #[test]
    fn test_intra_zone_routing_generates_direct_waypoint() {
        let synth = QuestRouteSynthesizer::new();
        let fact = W101QuestFact::parse_from_text(
            "The Lore of Magic",
            "Talk to Bartleby in Ravenwood",
            true,
            None,
        )
        .expect("Valid fact");

        let current_pose = Pose2D::new(0.0, 0.0, 0.0);
        let route = synth
            .plan_route(&fact, ZONE_RAVENWOOD, Some(&current_pose))
            .expect("Route synthesis should succeed");

        assert_eq!(route.starting_zone, ZONE_RAVENWOOD);
        assert_eq!(route.destination_zone, ZONE_RAVENWOOD);
        assert_eq!(route.target_anchor_name, "Bartleby");
        assert_eq!(route.zone_hops.len(), 0);
        assert_eq!(route.waypoints.len(), 1);
        assert_eq!(route.waypoints[0], Vec2D::new(0.0, 150.0));
    }

    #[test]
    fn test_inter_zone_routing_office_to_ravenwood() {
        let synth = QuestRouteSynthesizer::new();
        let fact = W101QuestFact::parse_from_text(
            "The Lore of Magic",
            "Talk to Bartleby in Ravenwood",
            true,
            None,
        )
        .expect("Valid fact");

        let route = synth
            .plan_route(&fact, ZONE_HEADMASTER_OFFICE, None)
            .expect("Inter-zone route synthesis should succeed");

        assert_eq!(route.starting_zone, ZONE_HEADMASTER_OFFICE);
        assert_eq!(route.destination_zone, ZONE_RAVENWOOD);
        assert_eq!(
            route.zone_hops,
            vec!["travel_office_to_commons", "travel_commons_to_ravenwood"]
        );
        // Waypoint 0: Office door to Commons
        // Waypoint 1: Commons tunnel to Ravenwood
        // Waypoint 2: Bartleby in Ravenwood
        assert_eq!(route.waypoints.len(), 3);
        assert_eq!(route.waypoints[0], Vec2D::new(0.0, -120.0));
        assert_eq!(route.waypoints[1], Vec2D::new(250.0, 480.0));
        assert_eq!(route.waypoints[2], Vec2D::new(0.0, 150.0));
        assert!(route.total_cost > 0.0);
    }

    #[test]
    fn test_inter_zone_routing_commons_to_triton() {
        let synth = QuestRouteSynthesizer::new();
        let fact = W101QuestFact::parse_from_text(
            "Trouble on Triton Avenue",
            "Talk to Susie Gryphonbane in Triton Avenue",
            true,
            None,
        )
        .expect("Valid fact");

        let route = synth
            .plan_route(&fact, ZONE_COMMONS, None)
            .expect("Inter-zone route synthesis should succeed");

        assert_eq!(route.starting_zone, ZONE_COMMONS);
        assert_eq!(route.destination_zone, ZONE_TRITON_AVENUE);
        assert_eq!(
            route.zone_hops,
            vec!["travel_commons_to_olde_town", "travel_olde_town_to_triton"]
        );
        assert_eq!(route.waypoints.len(), 3);
        assert_eq!(route.waypoints[2], Vec2D::new(350.0, -200.0)); // Susie Gryphonbane
    }

    #[test]
    fn test_quest_chain_lifecycle_and_advance() {
        let mut chain = lore_of_magic_chain();
        assert_eq!(chain.total_steps(), 3);
        assert!(!chain.is_complete());
        assert_eq!(chain.current_step_index, 0);

        let s1 = chain.current_step().unwrap();
        assert_eq!(s1.target_entity_or_landmark, "Merle Ambrose");

        // Advance to step 1
        let s2 = chain.advance().unwrap();
        assert_eq!(s2.target_entity_or_landmark, "Bartleby");
        assert_eq!(chain.current_step_index, 1);

        // Advance to step 2 (turn-in)
        let s3 = chain.advance().unwrap();
        assert_eq!(s3.target_entity_or_landmark, "Merle Ambrose");
        assert_eq!(chain.current_step_index, 2);

        // Complete chain
        let s_end = chain.advance();
        assert!(s_end.is_none());
        assert!(chain.is_complete());
    }

    #[test]
    fn test_enrollment_chain_has_all_schools() {
        let chain = enrollment_chain();
        assert_eq!(chain.total_steps(), 7);
        let npcs: Vec<&str> = chain
            .steps
            .iter()
            .map(|s| s.target_entity_or_landmark.as_str())
            .collect();

        assert_eq!(
            npcs,
            vec![
                "Professor Dalia Falmea",
                "Professor Lydia Greyrose",
                "Professor Halston Balestrom",
                "Professor Cyrus Drake",
                "Professor Moolinda Wu",
                "Malorn Ashthorn",
                "Merle Ambrose"
            ]
        );
    }

    #[test]
    fn test_fast_travel_recall_to_commons_and_mark_routing() {
        let synthesizer = QuestRouteSynthesizer::new();
        let mut gatekeeper = TeleportGatekeeper::default();

        // 1. From Triton Avenue to Merle Ambrose in Headmaster's Office
        // Full walking route is 3 hops (Triton -> Olde Town -> Commons -> Office)
        let fact_ambrose = W101QuestFact::parse_from_text(
            "Report to Merle",
            "Talk to Merle Ambrose in Headmaster's Office",
            true,
            None,
        )
        .unwrap();

        // RecallToCommons shortcut test
        let (route_fast, decision) = synthesizer
            .plan_route_with_fast_travel(
                &fact_ambrose,
                ZONE_TRITON_AVENUE,
                None,
                &gatekeeper,
                0.0,
                false,
            )
            .expect("Fast travel route planned");

        assert!(matches!(
            decision,
            TeleportDecision::ExecuteTeleport {
                teleport_type: TeleportType::RecallToCommons,
                ..
            }
        ));
        assert_eq!(route_fast.zone_hops[0], "fast_travel_recall_to_commons");
        assert_eq!(route_fast.zone_hops[1], "travel_commons_to_office");

        // 2. Recall to Mark shortcut test
        // Mark Merle Ambrose at (0.0, 50.0, 0.0)
        let mark_pose = Pose2D::new(0.0, 50.0, 0.0);
        let _ = gatekeeper
            .mark_location(
                0.0,
                "WizardCity_HeadmastersOffice",
                mark_pose,
                Some("Merle Ambrose".to_string()),
                Some(1.0),
            )
            .unwrap();

        let (route_mark, decision_mark) = synthesizer
            .plan_route_with_fast_travel(
                &fact_ambrose,
                ZONE_TRITON_AVENUE,
                None,
                &gatekeeper,
                35000.0,
                false,
            )
            .expect("Mark fast travel route planned");

        assert!(matches!(
            decision_mark,
            TeleportDecision::ExecuteTeleport {
                teleport_type: TeleportType::RecallToMark,
                ..
            }
        ));
        assert_eq!(route_mark.zone_hops[0], "fast_travel_recall_to_mark");
    }
}
