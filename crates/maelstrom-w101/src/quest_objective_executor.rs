//! `quest_objective_executor`: Dynamic objective lifecycle tracker, combat engagement policy,
//! and automated progression engine for Wizard101 quest archetypes.
//!
//! Bridges high-level quest facts (`W101QuestFact`), spatial landmarks/anchors (`SpatialAnchor`),
//! navigation hazard policies (`MobEngagementPolicy`), and post-combat victory accounting
//! to autonomously satisfy and advance multi-step quest chains.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.quest.objective-track",
        inputs: &["quest-fact", "arrival", "combat-result"],
        outputs: &["objective-status", "engagement-policy"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Intent,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use serde::{Deserialize, Serialize};

use maelstrom_core::steering::Pose2D;

use crate::quest_domain::find_spatial_anchor;
use crate::quest_interpreter::{QuestArchetype, W101QuestFact};

/// Current status of an active quest objective.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjectiveStatus {
    /// Objective is actively being pursued.
    InProgress { current: u32, required: u32 },
    /// Objective requirements have been satisfied (ready for turn-in or next chain step).
    Satisfied,
    /// Objective is finalized and completed.
    Completed,
}

/// Navigation policy dictating how hostile mob encounters are arbitrated during traversal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MobEngagementPolicy {
    /// Evade all hostile mob patrols (standard safety avoidance).
    EvadeAll,
    /// Steer toward and engage mobs matching the target name to pull into combat.
    EngageTargetMob {
        target_mob: String,
        engagement_radius: f64,
    },
}

/// Dynamic objective executor and combat engagement arbiter for an active quest fact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestObjectiveExecutor {
    fact: W101QuestFact,
    status: ObjectiveStatus,
    current_count: u32,
    required_count: u32,
    target_coordinates: Option<(f64, f64, f64)>,
}

impl QuestObjectiveExecutor {
    /// Creates a new `QuestObjectiveExecutor` initialized for the given quest fact.
    pub fn new(fact: W101QuestFact) -> Self {
        let required_count = fact.required_count.max(1);
        let current_count = fact.current_count.min(required_count);

        let target_coordinates = find_spatial_anchor(fact.world_target()).map(|a| (a.x, a.y, a.z));

        let status = if current_count >= required_count {
            ObjectiveStatus::Satisfied
        } else {
            ObjectiveStatus::InProgress {
                current: current_count,
                required: required_count,
            }
        };

        Self {
            fact,
            status,
            current_count,
            required_count,
            target_coordinates,
        }
    }

    #[inline]
    pub fn fact(&self) -> &W101QuestFact {
        &self.fact
    }

    #[inline]
    pub fn status(&self) -> ObjectiveStatus {
        self.status
    }

    #[inline]
    pub fn is_satisfied(&self) -> bool {
        matches!(
            self.status,
            ObjectiveStatus::Satisfied | ObjectiveStatus::Completed
        )
    }

    #[inline]
    pub fn is_completed(&self) -> bool {
        self.status == ObjectiveStatus::Completed
    }

    #[inline]
    pub fn current_count(&self) -> u32 {
        self.current_count
    }

    #[inline]
    pub fn required_count(&self) -> u32 {
        self.required_count
    }

    /// Progress completion ratio in `[0.0, 1.0]`.
    #[inline]
    pub fn progress_ratio(&self) -> f64 {
        if self.required_count == 0 {
            1.0
        } else {
            (self.current_count as f64 / self.required_count as f64).clamp(0.0, 1.0)
        }
    }

    /// Resolves the mob encounter engagement policy based on objective archetype and vitals safety.
    ///
    /// If vitals are unsafe (low health/mana), always enforces `EvadeAll` to prevent suicide pulls.
    pub fn engagement_policy(&self, vitals_safe: bool) -> MobEngagementPolicy {
        if !vitals_safe || self.is_satisfied() {
            return MobEngagementPolicy::EvadeAll;
        }

        match self.fact.archetype {
            QuestArchetype::DefeatCount | QuestArchetype::DefeatAndCollect => {
                MobEngagementPolicy::EngageTargetMob {
                    target_mob: String::from(self.fact.world_target()),
                    engagement_radius: 60.0,
                }
            }
            _ => MobEngagementPolicy::EvadeAll,
        }
    }

    /// Evaluates proximity arrival at the target landmark or anchor coordinates.
    ///
    /// For `ExploreLandmark`, arrival within `arrival_tolerance` satisfies the objective.
    pub fn evaluate_arrival(&mut self, current_pose: &Pose2D, arrival_tolerance: f64) -> bool {
        if self.is_satisfied() {
            return false;
        }

        if let Some((target_x, target_y, _)) = self.target_coordinates {
            let dx = current_pose.x - target_x;
            let dy = current_pose.y - target_y;
            let dist = (dx * dx + dy * dy).sqrt();

            if dist <= arrival_tolerance {
                if self.fact.archetype == QuestArchetype::ExploreLandmark {
                    self.current_count = self.required_count;
                    self.status = ObjectiveStatus::Satisfied;
                    return true;
                }
            }
        }

        false
    }

    /// Records mob victory from a completed combat encounter.
    ///
    /// For `DefeatCount`, increments `current_count` by `defeated_mobs`.
    /// For a loot objective the observed journal supplies the item count.
    /// Returns `true` if this victory transitioned the objective to `Satisfied`.
    pub fn record_combat_victory(&mut self, defeated_mobs: u32) -> bool {
        if self.is_satisfied() {
            return false;
        }

        match self.fact.archetype {
            QuestArchetype::DefeatCount => {
                self.current_count = self
                    .current_count
                    .saturating_add(defeated_mobs)
                    .min(self.required_count);
                if self.current_count >= self.required_count {
                    self.status = ObjectiveStatus::Satisfied;
                    true
                } else {
                    self.status = ObjectiveStatus::InProgress {
                        current: self.current_count,
                        required: self.required_count,
                    };
                    false
                }
            }
            _ => false,
        }
    }

    /// Records gathered collectibles from an interaction pulse.
    ///
    /// For `InteractGather`, increments `current_count` by `count`.
    /// Returns `true` if this gathering transitioned the objective to `Satisfied`.
    pub fn record_interact_gathered(&mut self, count: u32) -> bool {
        if self.is_satisfied() {
            return false;
        }

        if self.fact.archetype == QuestArchetype::InteractGather {
            self.current_count = (self.current_count + count).min(self.required_count);
            if self.current_count >= self.required_count {
                self.status = ObjectiveStatus::Satisfied;
                true
            } else {
                self.status = ObjectiveStatus::InProgress {
                    current: self.current_count,
                    required: self.required_count,
                };
                false
            }
        } else {
            false
        }
    }

    /// Marks dialogue interaction complete for `TalkToNpc`.
    ///
    /// Returns `true` if this completed the objective.
    pub fn mark_dialogue_finished(&mut self) -> bool {
        if self.is_satisfied() {
            return false;
        }

        if self.fact.archetype == QuestArchetype::TalkToNpc {
            self.current_count = self.required_count;
            self.status = ObjectiveStatus::Satisfied;
            true
        } else {
            false
        }
    }

    /// Finalizes the objective into `Completed` status.
    pub fn mark_completed(&mut self) {
        self.status = ObjectiveStatus::Completed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_talk_to_npc_objective_lifecycle() {
        let fact = W101QuestFact::parse_from_text(
            "The Lore of Magic",
            "Talk to Merle Ambrose in HeadmasterOffice",
            true,
            None,
        )
        .expect("Valid fact");

        let mut exec = QuestObjectiveExecutor::new(fact);
        assert_eq!(
            exec.status(),
            ObjectiveStatus::InProgress {
                current: 0,
                required: 1
            }
        );
        assert!(!exec.is_satisfied());
        assert_eq!(exec.engagement_policy(true), MobEngagementPolicy::EvadeAll);

        // Finish dialogue with Ambrose
        let satisfied = exec.mark_dialogue_finished();
        assert!(satisfied);
        assert!(exec.is_satisfied());
        assert_eq!(exec.status(), ObjectiveStatus::Satisfied);
        assert_eq!(exec.current_count(), 1);
        assert_eq!(exec.progress_ratio(), 1.0);
    }

    #[test]
    fn test_defeat_count_objective_lifecycle_and_combat_victory() {
        let fact = W101QuestFact::parse_from_text(
            "Unicorn Way",
            "Defeat 3 Lost Souls in Unicorn Way",
            true,
            None,
        )
        .expect("Valid fact");

        let mut exec = QuestObjectiveExecutor::new(fact);
        assert_eq!(
            exec.status(),
            ObjectiveStatus::InProgress {
                current: 0,
                required: 3
            }
        );
        assert!(!exec.is_satisfied());
        assert_eq!(exec.progress_ratio(), 0.0);

        // Vitals safe -> Engages Lost Souls
        assert_eq!(
            exec.engagement_policy(true),
            MobEngagementPolicy::EngageTargetMob {
                target_mob: "Lost Souls".to_string(),
                engagement_radius: 60.0,
            }
        );

        // Vitals low -> Overrides to EvadeAll
        assert_eq!(exec.engagement_policy(false), MobEngagementPolicy::EvadeAll);

        // Victory 1: 1 Lost Soul defeated
        let sat1 = exec.record_combat_victory(1);
        assert!(!sat1);
        assert_eq!(exec.current_count(), 1);
        assert_eq!(
            exec.status(),
            ObjectiveStatus::InProgress {
                current: 1,
                required: 3
            }
        );

        // Victory 2: 2 Lost Souls defeated in a double-mob battle
        let sat2 = exec.record_combat_victory(2);
        assert!(sat2);
        assert!(exec.is_satisfied());
        assert_eq!(exec.current_count(), 3);
        assert_eq!(exec.status(), ObjectiveStatus::Satisfied);

        // Once satisfied, policy defaults to EvadeAll
        assert_eq!(exec.engagement_policy(true), MobEngagementPolicy::EvadeAll);
    }

    #[test]
    fn test_explore_landmark_objective_lifecycle_and_proximity() {
        let fact = W101QuestFact::parse_from_text(
            "The Fireglobe",
            "Explore Fireglobe Theatre in Firecat Alley",
            true,
            None,
        )
        .expect("Valid fact");

        let mut exec = QuestObjectiveExecutor::new(fact);
        assert!(!exec.is_satisfied());
        assert_eq!(exec.engagement_policy(true), MobEngagementPolicy::EvadeAll);

        // Character is far away (e.g. 0.0, 0.0 vs Theatre at 650.0, -120.0)
        let far_pose = Pose2D::new(0.0, 0.0, 0.0);
        let sat_far = exec.evaluate_arrival(&far_pose, 50.0);
        assert!(!sat_far);
        assert!(!exec.is_satisfied());

        // Character enters arrival proximity of Fireglobe Theatre (e.g. 640.0, -115.0)
        let near_pose = Pose2D::new(640.0, -115.0, 0.0);
        let sat_near = exec.evaluate_arrival(&near_pose, 50.0);
        assert!(sat_near);
        assert!(exec.is_satisfied());
        assert_eq!(exec.status(), ObjectiveStatus::Satisfied);
    }

    #[test]
    fn test_interact_gather_objective_lifecycle() {
        let fact = W101QuestFact::parse_from_text(
            "Find the Smiths",
            "Collect 2 Smiths in Wizard City",
            false,
            None,
        )
        .expect("Valid fact");

        let mut exec = QuestObjectiveExecutor::new(fact);
        assert_eq!(exec.required_count(), 2);
        assert_eq!(exec.current_count(), 0);

        // Gather 1 Smith
        let sat1 = exec.record_interact_gathered(1);
        assert!(!sat1);
        assert_eq!(exec.current_count(), 1);

        // Gather second Smith
        let sat2 = exec.record_interact_gathered(1);
        assert!(sat2);
        assert!(exec.is_satisfied());
        assert_eq!(exec.current_count(), 2);
    }
}
