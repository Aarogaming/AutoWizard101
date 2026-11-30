#![forbid(unsafe_code)]
//! `durable_scheduler`: Calendar `MisfirePolicy`, `SessionPacingEnvelope`,
//! Earliest Deadline First (`EDF`) arbitration, and Temporal-style deterministic
//! `WorkflowEventLog` replay (`PROP-DURABLE-SCHED-01`). Strictly in-process; never `schtasks`.

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MisfirePolicy {
    Skip,
    FireNow,
    Coalesce,
}

/// Evaluates how many missed scheduled triggers should execute upon resume.
pub fn resolve_misfires(policy: MisfirePolicy, missed_count: u32) -> u32 {
    if missed_count == 0 {
        return 0;
    }
    match policy {
        MisfirePolicy::Skip => 0,
        MisfirePolicy::FireNow => missed_count,
        MisfirePolicy::Coalesce => 1,
    }
}

/// Per-workspace max continuous runtime + mandatory cool-down envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPacingEnvelope {
    pub max_continuous_ms: u64,
    pub cooldown_ms: u64,
}

impl SessionPacingEnvelope {
    pub fn must_cooldown(&self, active_elapsed_ms: u64) -> bool {
        active_elapsed_ms >= self.max_continuous_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledDeadlineTask {
    pub task_id: String,
    pub deadline_ms: u64,
}

/// Earliest Deadline First (EDF) selector.
pub fn pick_earliest_deadline(tasks: &[ScheduledDeadlineTask]) -> Option<&ScheduledDeadlineTask> {
    tasks.iter().min_by_key(|t| t.deadline_ms)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowMilestone {
    pub step_index: usize,
    pub card_id: String,
    pub committed: bool,
}

/// Temporal-style deterministic workflow history allowing mid-route resume after crash.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowEventLog {
    pub milestones: Vec<WorkflowMilestone>,
}

impl WorkflowEventLog {
    pub fn record_commit(&mut self, step_index: usize, card_id: impl Into<String>) {
        self.milestones.push(WorkflowMilestone {
            step_index,
            card_id: card_id.into(),
            committed: true,
        });
    }

    /// Returns the next uncommitted step index to resume from after a client/host restart.
    pub fn resume_from_step(&self) -> usize {
        self.milestones
            .iter()
            .filter(|m| m.committed)
            .map(|m| m.step_index + 1)
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misfire_edf_pacing_and_durable_resume_behave_deterministically() {
        assert_eq!(resolve_misfires(MisfirePolicy::Skip, 4), 0);
        assert_eq!(resolve_misfires(MisfirePolicy::FireNow, 4), 4);
        assert_eq!(resolve_misfires(MisfirePolicy::Coalesce, 4), 1);

        let pacing = SessionPacingEnvelope {
            max_continuous_ms: 3_600_000,
            cooldown_ms: 300_000,
        };
        assert!(!pacing.must_cooldown(1_000_000));
        assert!(pacing.must_cooldown(3_600_000));

        let tasks = alloc::vec![
            ScheduledDeadlineTask { task_id: "daily".into(), deadline_ms: 5000 },
            ScheduledDeadlineTask { task_id: "buff".into(), deadline_ms: 1200 },
        ];
        assert_eq!(pick_earliest_deadline(&tasks).unwrap().task_id, "buff");

        let mut log = WorkflowEventLog::default();
        log.record_commit(0, "step_a");
        log.record_commit(1, "step_b");
        assert_eq!(log.resume_from_step(), 2);
    }
}
