#![forbid(unsafe_code)]
//! `durable_scheduler`: Calendar `MisfirePolicy`, `SessionPacingEnvelope`,
//! Earliest Deadline First (`EDF`) arbitration, and Temporal-style deterministic
//! `WorkflowEventLog` replay (`PROP-DURABLE-SCHED-01`). Strictly in-process; never `schtasks`.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.scheduling.durable",
        inputs: &["deadlines", "workflow-events"],
        outputs: &["schedule-decisions"],
        subscribes: &[crate::data_service::DataTopic::Intent, crate::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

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

/// Supported recurrence frequency for the zero-dependency RFC-5545 `RRULE` subset
/// (`PROP-DURABLE-SCHED-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RruleFreq {
    Minutely,
    Hourly,
    Daily,
    Weekly,
}

impl RruleFreq {
    const fn step_ms(self) -> u64 {
        match self {
            Self::Minutely => 60_000,
            Self::Hourly => 3_600_000,
            Self::Daily => 86_400_000,
            Self::Weekly => 604_800_000,
        }
    }
}

/// Deterministic zero-dependency subset of RFC-5545 `RRULE` (`FREQ`, `INTERVAL`, optional `COUNT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RruleSpec {
    pub freq: RruleFreq,
    pub interval: u32,
    pub count: Option<u32>,
}

impl RruleSpec {
    /// Parses an RFC-5545 subset string such as `"FREQ=DAILY;INTERVAL=2;COUNT=5"`.
    pub fn parse(rule: &str) -> Result<Self, String> {
        let mut freq: Option<RruleFreq> = None;
        let mut interval: u32 = 1;
        let mut count: Option<u32> = None;

        for part in rule.trim().split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                return Err(alloc::format!("malformed RRULE clause: {trimmed}"));
            };
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.trim().to_ascii_uppercase().as_str() {
                        "MINUTELY" => RruleFreq::Minutely,
                        "HOURLY" => RruleFreq::Hourly,
                        "DAILY" => RruleFreq::Daily,
                        "WEEKLY" => RruleFreq::Weekly,
                        other => return Err(alloc::format!("unsupported RRULE FREQ: {other}")),
                    });
                }
                "INTERVAL" => {
                    let parsed = v
                        .trim()
                        .parse::<u32>()
                        .map_err(|_| alloc::format!("invalid RRULE INTERVAL: {v}"))?;
                    if parsed == 0 {
                        return Err(String::from("RRULE INTERVAL must be >= 1"));
                    }
                    interval = parsed;
                }
                "COUNT" => {
                    let parsed = v
                        .trim()
                        .parse::<u32>()
                        .map_err(|_| alloc::format!("invalid RRULE COUNT: {v}"))?;
                    if parsed == 0 {
                        return Err(String::from("RRULE COUNT must be >= 1"));
                    }
                    count = Some(parsed);
                }
                other => return Err(alloc::format!("unsupported RRULE key: {other}")),
            }
        }

        let freq = freq.ok_or_else(|| String::from("RRULE missing required FREQ"))?;
        Ok(Self {
            freq,
            interval,
            count,
        })
    }

    /// Computes the next occurrence strictly after `after_ms` anchored at `anchor_ms`.
    /// Returns `None` if `COUNT` has already been exhausted.
    pub fn next_occurrence_ms(&self, anchor_ms: u64, after_ms: u64) -> Option<u64> {
        let step_ms = self
            .freq
            .step_ms()
            .saturating_mul(self.interval.max(1) as u64);
        if step_ms == 0 {
            return None;
        }
        let next_index: u64 = if after_ms < anchor_ms {
            0
        } else {
            (after_ms - anchor_ms) / step_ms + 1
        };
        if let Some(limit) = self.count {
            if next_index >= limit as u64 {
                return None;
            }
        }
        anchor_ms.checked_add(next_index.saturating_mul(step_ms))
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
            ScheduledDeadlineTask {
                task_id: "daily".into(),
                deadline_ms: 5000
            },
            ScheduledDeadlineTask {
                task_id: "buff".into(),
                deadline_ms: 1200
            },
        ];
        assert_eq!(pick_earliest_deadline(&tasks).unwrap().task_id, "buff");

        let mut log = WorkflowEventLog::default();
        log.record_commit(0, "step_a");
        log.record_commit(1, "step_b");
        assert_eq!(log.resume_from_step(), 2);
    }

    #[test]
    fn rrule_subset_parses_and_computes_bounded_next_occurrences() {
        let rule = RruleSpec::parse("FREQ=DAILY;INTERVAL=2;COUNT=3").expect("parse rrule");
        let day = 86_400_000u64;
        assert_eq!(rule.next_occurrence_ms(1_000, 500), Some(1_000));
        assert_eq!(rule.next_occurrence_ms(1_000, 1_000), Some(1_000 + 2 * day));
        assert_eq!(
            rule.next_occurrence_ms(1_000, 1_000 + 2 * day),
            Some(1_000 + 4 * day)
        );
        // COUNT=3 means indices 0, 1, 2 only -> index 3 returns None
        assert_eq!(rule.next_occurrence_ms(1_000, 1_000 + 4 * day), None);

        assert!(RruleSpec::parse("INTERVAL=2").is_err());
        assert!(RruleSpec::parse("FREQ=DAILY;INTERVAL=0").is_err());
    }
}
