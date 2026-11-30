#![forbid(unsafe_code)]
//! `classic_ml`: Pure-software "AI-without-AI" engines (`PROP-CLASSIC-ML-01`):
//! 1. UCB1 / Confidence-Bounded Bandit (`Yes / No / Maybe`) for recovery-card selection.
//! 2. Lossless Grammar Induction (`BPE`/`Sequitur`-style) for mining hierarchical `SubDeck`s
//!    from raw Shadow Mode `InputRoll` action traces.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BanditVerdict {
    /// High mean success rate with tight confidence interval -> exploit.
    Yes,
    /// Low mean success rate with tight confidence interval -> prune.
    No,
    /// Insufficient trials / wide confidence interval -> explore.
    Maybe,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmStats {
    pub arm_id: String,
    pub trials: u64,
    pub successes: f64,
}

impl ArmStats {
    pub fn mean(&self) -> f64 {
        if self.trials == 0 {
            0.5
        } else {
            self.successes / (self.trials as f64)
        }
    }

    pub fn confidence_radius(&self, total_trials: u64) -> f64 {
        if self.trials == 0 {
            return 1.0;
        }
        let n = (total_trials.max(1) as f64).ln().max(1.0);
        ((2.0 * n) / (self.trials as f64)).sqrt()
    }

    pub fn verdict(&self, total_trials: u64) -> BanditVerdict {
        let _ = total_trials;
        if self.trials < 3 || (1.0 / (self.trials as f64).sqrt()) > 0.35 {
            BanditVerdict::Maybe
        } else if self.mean() >= 0.65 {
            BanditVerdict::Yes
        } else {
            BanditVerdict::No
        }
    }
}

/// Pure-CPU UCB1 Bandit for `CardWatchdog` recovery selection without hardcoded priorities.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecoveryBandit {
    arms: BTreeMap<String, ArmStats>,
    total_trials: u64,
}

impl RecoveryBandit {
    pub fn register_arm(&mut self, arm_id: impl Into<String>) {
        let id = arm_id.into();
        self.arms.entry(id.clone()).or_insert(ArmStats {
            arm_id: id,
            trials: 0,
            successes: 0.0,
        });
    }

    pub fn select_best<'a>(&self, legal_arms: &[&'a str]) -> Option<&'a str> {
        let mut best: Option<(&'a str, f64)> = None;
        for &arm in legal_arms {
            let score = match self.arms.get(arm) {
                None => f64::INFINITY,
                Some(st) if st.trials == 0 => f64::INFINITY,
                Some(st) => st.mean() + 0.5 * st.confidence_radius(self.total_trials),
            };
            if best.is_none_or(|(_, b)| score > b) {
                best = Some((arm, score));
            }
        }
        best.map(|(id, _)| id)
    }

    pub fn record_outcome(&mut self, arm_id: &str, success: bool) {
        self.register_arm(arm_id);
        self.total_trials += 1;
        if let Some(arm) = self.arms.get_mut(arm_id) {
            arm.trials += 1;
            if success {
                arm.successes += 1.0;
            }
        }
    }

    pub fn arm_verdict(&self, arm_id: &str) -> BanditVerdict {
        self.arms
            .get(arm_id)
            .map(|a| a.verdict(self.total_trials))
            .unwrap_or(BanditVerdict::Maybe)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinedSkillRule {
    pub symbol: String,
    pub expansion: Vec<String>,
    pub frequency: usize,
}

/// Mines repeated action sequences from a flat `InputRoll` trace into hierarchical
/// `SubDeck` production rules via lossless bigram compression (`Sequitur`/`BPE` style).
pub fn mine_repeated_subdecks(trace: &[&str], min_frequency: usize) -> Vec<MinedSkillRule> {
    let mut seq: Vec<String> = trace.iter().map(|s| (*s).to_string()).collect();
    let mut rules = Vec::new();
    let mut rule_idx = 0usize;

    loop {
        if seq.len() < 2 {
            break;
        }
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        for pair in seq.windows(2) {
            *counts
                .entry((pair[0].clone(), pair[1].clone()))
                .or_insert(0) += 1;
        }
        let Some(((a, b), freq)) = counts.into_iter().max_by_key(|(_, c)| *c) else {
            break;
        };
        if freq < min_frequency.max(2) {
            break;
        }
        rule_idx += 1;
        let sym = format!("skill_rule_{rule_idx}");
        rules.push(MinedSkillRule {
            symbol: sym.clone(),
            expansion: alloc::vec![a.clone(), b.clone()],
            frequency: freq,
        });

        let mut next_seq = Vec::with_capacity(seq.len());
        let mut i = 0;
        while i < seq.len() {
            if i + 1 < seq.len() && seq[i] == a && seq[i + 1] == b {
                next_seq.push(sym.clone());
                i += 2;
            } else {
                next_seq.push(seq[i].clone());
                i += 1;
            }
        }
        seq = next_seq;
    }

    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bandit_collapses_maybe_to_yes_and_no_and_selects_winner() {
        let mut bandit = RecoveryBandit::default();
        bandit.register_arm("jump_forward");
        bandit.register_arm("strafe_left");
        assert_eq!(bandit.arm_verdict("jump_forward"), BanditVerdict::Maybe);

        for _ in 0..10 {
            bandit.record_outcome("jump_forward", true);
            bandit.record_outcome("strafe_left", false);
        }
        assert_eq!(bandit.arm_verdict("jump_forward"), BanditVerdict::Yes);
        assert_eq!(bandit.arm_verdict("strafe_left"), BanditVerdict::No);
        assert_eq!(
            bandit.select_best(&["strafe_left", "jump_forward"]),
            Some("jump_forward")
        );
    }

    #[test]
    fn sequitur_miner_extracts_repeated_subdeck_skills() {
        let trace = [
            "OpenInv", "ClickSlot", "CloseInv",
            "Walk",
            "OpenInv", "ClickSlot", "CloseInv",
            "Walk",
            "OpenInv", "ClickSlot", "CloseInv",
        ];
        let rules = mine_repeated_subdecks(&trace, 2);
        assert!(rules.len() >= 2);
        assert_eq!(rules[0].frequency, 3);
    }
}
