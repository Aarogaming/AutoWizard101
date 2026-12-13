//! Wizard101's canonical behavior tree: the typed blackboard and the priority tree
//! assembled from `maelstrom_core::behavior_tree`'s generic node types. Adheres to
//! `Facts ≠ Authority ≠ Actions`.

use alloc::string::String;
use alloc::vec::Vec;
use maelstrom_core::behavior_tree::{ActionNode, BtStatus, ConditionNode, Selector, Sequence};

/// Domain typed blackboard for Wizard101 autonomous orchestration.
/// Contains verified observation facts and emitted action proposals.
/// Adheres to `Facts ≠ Authority ≠ Actions`.
#[derive(Debug, Clone, PartialEq)]
pub struct W101Blackboard {
    pub in_combat: bool,
    pub mana_pct: f64,
    pub health_pct: f64,
    pub has_potion: bool,
    pub is_stuck: bool,
    pub current_zone: String,
    pub active_goal: Option<String>,
    pub active_waypoints: Vec<(f64, f64, f64)>,
    pub current_pose: (f64, f64, f64),
    pub proposal_channel: Option<String>,
    pub combat_turn_action: Option<String>,
    pub active_detour: Option<maelstrom_core::costmap::DetourCandidate>,
    pub detour_budget: f64,
    /// Appended to on every navigation and combat tick. Nothing in the tree or in `MaelstromAutonomyBridge`
    /// clears it, and the bridge clones all of it into every `AutonomyCycleResult`.
    pub status_log: Vec<String>,
}

impl W101Blackboard {
    pub fn new() -> Self {
        Self {
            in_combat: false,
            mana_pct: 1.0,
            health_pct: 1.0,
            has_potion: true,
            is_stuck: false,
            current_zone: String::from("WizardCity_Commons"),
            active_goal: None,
            active_waypoints: Vec::new(),
            current_pose: (0.0, 0.0, 0.0),
            proposal_channel: None,
            combat_turn_action: None,
            active_detour: None,
            detour_budget: 35.0,
            status_log: Vec::new(),
        }
    }
}

impl Default for W101Blackboard {
    fn default() -> Self {
        Self::new()
    }
}

/// Assembles the canonical W101 Recovery & Questing Priority Behavior Tree.
/// Priority order:
/// 1. Combat Interruption (Highest)
/// 2. Vital Recovery (Potion)
/// 3. Kinematic Stuck Recovery
/// 4. Opportunistic Detour
/// 5. Quest Navigation
/// 6. Idle Fallback (Lowest)
///
/// Several leaves only set `proposal_channel`: the branch-1 action never finishes, the potion action assumes it
/// worked (it writes the restored values itself), nothing outside tests sets `is_stuck`, and navigation runs no
/// path search (waypoints come from the caller).
pub fn build_w101_canonical_tree() -> Selector<W101Blackboard> {
    let mut root = Selector::new("W101RootSelector");

    // Branch 1: Combat Interruption (Priority 1)
    let mut combat_branch = Sequence::new("CombatBranch");
    combat_branch.add_child(ConditionNode::new(
        "CheckInCombat",
        |bb: &W101Blackboard| bb.in_combat,
    ));
    combat_branch.add_child(ActionNode::new(
        "ExecuteCombatTurn",
        |bb: &mut W101Blackboard| {
            if let Some(ref action) = bb.combat_turn_action {
                bb.proposal_channel = Some(alloc::format!("PROPOSAL:CombatTurn:{}", action));
            } else {
                bb.proposal_channel = Some(String::from("PROPOSAL:CombatTurn"));
            }
            bb.status_log.push(String::from("Combat turn proposed"));
            BtStatus::Running
        },
    ));
    root.add_child(combat_branch);

    // Branch 2: Vital Recovery (Priority 2)
    let mut potion_branch = Sequence::new("PotionRecoveryBranch");
    potion_branch.add_child(ConditionNode::new(
        "CheckNeedsPotion",
        |bb: &W101Blackboard| bb.mana_pct < 0.20 || bb.health_pct < 0.25,
    ));
    potion_branch.add_child(ConditionNode::new(
        "CheckHasPotion",
        |bb: &W101Blackboard| bb.has_potion,
    ));
    potion_branch.add_child(ActionNode::new(
        "DrinkPotionAction",
        |bb: &mut W101Blackboard| {
            bb.proposal_channel = Some(String::from("PROPOSAL:DrinkPotion"));
            bb.has_potion = false;
            bb.mana_pct = 1.0;
            bb.health_pct = 1.0;
            bb.status_log.push(String::from("Potion consumed"));
            BtStatus::Success
        },
    ));
    root.add_child(potion_branch);

    // Branch 3: Kinematic Stuck Recovery (Priority 3)
    let mut stuck_branch = Sequence::new("StuckRecoveryBranch");
    stuck_branch.add_child(ConditionNode::new("CheckIsStuck", |bb: &W101Blackboard| {
        bb.is_stuck
    }));
    stuck_branch.add_child(ActionNode::new(
        "ExecuteUnstuckPulse",
        |bb: &mut W101Blackboard| {
            bb.proposal_channel = Some(String::from("PROPOSAL:UnstuckPulse"));
            bb.is_stuck = false;
            bb.status_log.push(String::from("Unstuck pulse executed"));
            BtStatus::Success
        },
    ));
    root.add_child(stuck_branch);

    // Branch 4: Opportunistic Detour (Priority 4)
    let mut detour_branch = Sequence::new("OpportunisticDetourBranch");
    detour_branch.add_child(ConditionNode::new(
        "CheckHasApprovedDetour",
        |bb: &W101Blackboard| bb.active_detour.as_ref().is_some_and(|d| d.approved),
    ));
    detour_branch.add_child(ActionNode::new(
        "ExecuteDetourHarvest",
        |bb: &mut W101Blackboard| {
            if let Some(ref detour) = bb.active_detour {
                let dx = bb.current_pose.0 - detour.position.0;
                let dy = bb.current_pose.1 - detour.position.1;
                let dz = bb.current_pose.2 - detour.position.2;
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();

                if dist <= 3.5 {
                    bb.proposal_channel = Some(alloc::format!(
                        "PROPOSAL:Interact:Detour:{}",
                        detour.entity_id
                    ));
                    bb.status_log
                        .push(alloc::format!("Detour node {} harvested", detour.entity_id));
                    bb.active_detour = None;
                    BtStatus::Success
                } else {
                    bb.proposal_channel = Some(alloc::format!(
                        "PROPOSAL:SteerDetour:{:.1},{:.1}",
                        detour.position.0,
                        detour.position.1
                    ));
                    BtStatus::Running
                }
            } else {
                BtStatus::Failure
            }
        },
    ));
    root.add_child(detour_branch);

    // Branch 5: Quest Navigation (Priority 5)
    let mut nav_branch = Sequence::new("QuestNavigationBranch");
    nav_branch.add_child(ConditionNode::new("CheckHasGoal", |bb: &W101Blackboard| {
        bb.active_goal.is_some()
    }));
    nav_branch.add_child(ActionNode::new(
        "FollowNavMeshPath",
        |bb: &mut W101Blackboard| {
            if bb.active_waypoints.is_empty() {
                bb.active_goal = None;
                bb.proposal_channel = Some(String::from("PROPOSAL:Arrival"));
                BtStatus::Success
            } else {
                bb.proposal_channel = Some(String::from("PROPOSAL:StepWaypoint"));
                bb.status_log.push(String::from("Stepping waypoint"));
                BtStatus::Running
            }
        },
    ));
    root.add_child(nav_branch);

    // Branch 6: Idle Fallback (Priority 6)
    root.add_child(ActionNode::new(
        "YieldIdleAction",
        |bb: &mut W101Blackboard| {
            bb.proposal_channel = Some(String::from("PROPOSAL:YieldIdle"));
            BtStatus::Success
        },
    ));

    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::behavior_tree::BtNode;

    #[test]
    fn test_priority_preemption_combat_aborts_navigation() {
        let mut tree = build_w101_canonical_tree();
        let mut bb = W101Blackboard::new();

        // 1. Initial state: Has active quest goal with waypoints -> Navigation runs
        bb.active_goal = Some(String::from("Quest_OldeTown"));
        bb.active_waypoints = alloc::vec![(10.0, 20.0, 0.0), (30.0, 40.0, 0.0)];

        let status1 = tree.tick(&mut bb);
        assert_eq!(status1, BtStatus::Running);
        assert_eq!(
            bb.proposal_channel.as_deref(),
            Some("PROPOSAL:StepWaypoint")
        );

        // 2. Interruption: Player pulled into combat!
        bb.in_combat = true;

        // On next tick, Priority Selector prioritizes Combat over Navigation immediately!
        let status2 = tree.tick(&mut bb);
        assert_eq!(status2, BtStatus::Running);
        assert_eq!(bb.proposal_channel.as_deref(), Some("PROPOSAL:CombatTurn"));

        // 3. Combat finishes: in_combat flips back to false
        bb.in_combat = false;

        // Next tick resumes Navigation branch
        let status3 = tree.tick(&mut bb);
        assert_eq!(status3, BtStatus::Running);
        assert_eq!(
            bb.proposal_channel.as_deref(),
            Some("PROPOSAL:StepWaypoint")
        );
    }
}
