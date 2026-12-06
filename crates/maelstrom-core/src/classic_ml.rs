#![forbid(unsafe_code)]
//! `classic_ml`: Pure-software "AI-without-AI" engines (`PROP-CLASSIC-ML-01`):
//! 1. UCB1 / Confidence-Bounded Bandit (`Yes / No / Maybe`) for recovery-card selection.
//! 2. Lossless Grammar Induction (`BPE`/`Sequitur`-style) for mining hierarchical `SubDeck`s
//!    from raw Shadow Mode `InputRoll` action traces.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.learning.classic",
        inputs: &["arm-outcomes", "action-sequences"],
        outputs: &["arm-verdict", "repeated-pairs"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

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

/// A repeated adjacent pair of steps, named so later rules can build on it.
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
        // Count only occurrences that can be replaced: `a a a` holds one `(a, a)`, not two.
        let mut free_from: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (at, pair) in seq.windows(2).enumerate() {
            let key = (pair[0].clone(), pair[1].clone());
            let free = free_from.entry(key.clone()).or_insert(0);
            if at >= *free {
                *free = at + 2;
                *counts.entry(key).or_insert(0) += 1;
            }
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

/// One verified `(Precondition -> Card -> Postcondition Delta)` execution step recorded during
/// human shadowing or sandbox exploration (`PROP-DISTILL-01` Behavioral Cratification).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedCardStepTrace {
    /// `RO` precondition bitmask active when this card began.
    pub ro_precondition_mask: u64,
    /// Relative `16×16` patch signature anchor (`0` for non-spatial key-chord cards).
    pub anchor_patch_hash: u64,
    /// Symbolic card identifier (must not be a raw `(x, y)` coordinate literal).
    pub card_id: String,
    /// Observed postcondition patch-cluster delta bitmask (`0` if no verifiable flip occurred).
    pub postcondition_delta_mask: u64,
    /// Proper-time (`ms`) taken to observe the postcondition flip.
    pub elapsed_ms: u32,
    /// `true` only when the postcondition was deterministically verified.
    pub verified_success: bool,
}

/// Compiled deterministic macro card distilled after `K` verified repetitions with zero fizzles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CratifiedMacroCard {
    /// Synthesized deterministic card ID (`cratified_macro_<n>`).
    pub macro_card_id: String,
    /// Ordered sequence of underlying primitive `card_id`s.
    pub member_card_ids: Vec<String>,
    /// Required entry `RO` precondition bitmask from the first primitive.
    pub entry_ro_precondition_mask: u64,
    /// Relative `16×16` patch signature anchor for the entry step.
    pub entry_anchor_patch_hash: u64,
    /// Net OR-accumulated postcondition delta bitmask that must flip for the compiled macro.
    pub net_postcondition_mask: u64,
    /// Bounded worst-case proper-time watchdog (`ms`) observed across verified runs (`+25%` guard).
    pub recommended_watchdog_ms: u32,
    /// Count of verified fault-free executions backing this cratified card.
    pub verified_repetitions: usize,
}

fn looks_like_raw_coordinate_token(card_id: &str) -> bool {
    let trimmed = card_id.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("click(")
        || lower.starts_with("moveto(")
        || (trimmed.contains(',') && trimmed.chars().any(|c| c.is_ascii_digit()))
}

/// Behavioral Cratification (`PROP-DISTILL-01` / `PROP-CLASSIC-ML-01`):
/// Compresses contiguous `window_len` (`>= 2`) subsequences of [`VerifiedCardStepTrace`] into
/// [`CratifiedMacroCard`] candidates *only* when the exact `(entry_precondition, anchor, cards,
/// net_postcondition)` tuple succeeds at least `min_verified_runs` times with zero unverified steps
/// and zero raw pixel-coordinate literals (Trap-1 guard).
#[must_use]
pub fn cratify_verified_card_sequences(
    traces: &[VerifiedCardStepTrace],
    window_len: usize,
    min_verified_runs: usize,
) -> Vec<CratifiedMacroCard> {
    let win = window_len.max(2);
    let min_runs = min_verified_runs.max(2);
    if traces.len() < win {
        return Vec::new();
    }

    type SigKey = (u64, u64, Vec<String>, u64);
    let mut buckets: BTreeMap<SigKey, (usize, u32, bool)> = BTreeMap::new();
    let mut i = 0usize;
    while i + win <= traces.len() {
        let slice = &traces[i..i + win];
        let all_valid = slice.iter().all(|s| {
            s.verified_success
                && s.postcondition_delta_mask != 0
                && !s.card_id.trim().is_empty()
                && !looks_like_raw_coordinate_token(&s.card_id)
        });
        if !all_valid {
            i += 1;
            continue;
        }
        let entry_pre = slice[0].ro_precondition_mask;
        let entry_anchor = slice[0].anchor_patch_hash;
        let cards: Vec<String> = slice.iter().map(|s| s.card_id.clone()).collect();
        let net_post = slice
            .iter()
            .fold(0u64, |acc, s| acc | s.postcondition_delta_mask);
        let total_ms = slice
            .iter()
            .fold(0u32, |acc, s| acc.saturating_add(s.elapsed_ms));

        let entry = buckets
            .entry((entry_pre, entry_anchor, cards, net_post))
            .or_insert((0, 0, true));
        entry.0 += 1;
        if total_ms > entry.1 {
            entry.1 = total_ms;
        }
        // Advance non-overlapping when matched to avoid double-counting self-overlapping runs.
        i += win;
    }

    let mut out = Vec::new();
    let mut idx = 0usize;
    for ((entry_pre, entry_anchor, cards, net_post), (count, max_ms, clean)) in buckets {
        if clean && count >= min_runs && net_post != 0 {
            idx += 1;
            let guard_ms = max_ms.saturating_add((max_ms / 4).max(50));
            out.push(CratifiedMacroCard {
                macro_card_id: format!("cratified_macro_{idx}"),
                member_card_ids: cards,
                entry_ro_precondition_mask: entry_pre,
                entry_anchor_patch_hash: entry_anchor,
                net_postcondition_mask: net_post,
                recommended_watchdog_ms: guard_ms,
                verified_repetitions: count,
            });
        }
    }
    out
}

/// Zero-dependency Balanced-Ternary (`{-1, 0, +1}`) Echo-State Reservoir (`PROP-CLASSIC-ML-01`).
///
/// Uses sparse deterministic ternary recurrent weights so temporal state updates require zero
/// floating-point multiplications on the recurrent connectivity matrix and zero heap allocation
/// inside `step`.
#[derive(Debug, Clone, PartialEq)]
pub struct TernaryEchoStateReservoir {
    size: usize,
    leak_rate: f32,
    /// Input ternary weights (`-1`, `0`, or `+1`) of length `size`.
    input_trits: Vec<i8>,
    /// Fixed fan-in (3 neighbors per unit) stored as `(src_idx, trit)` pairs of length `size * 3`.
    recurrent_edges: Vec<(usize, i8)>,
    state: Vec<f32>,
    scratch: Vec<f32>,
}

impl TernaryEchoStateReservoir {
    fn splitmix64(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Creates a deterministic sparse Balanced-Ternary reservoir of `size` units (`>= 4`).
    pub fn new(size: usize, seed: u64, leak_rate: f32) -> Self {
        let n = size.max(4);
        let alpha = leak_rate.clamp(0.05, 1.0);
        let mut rng = seed ^ 0xA5A5_5A5A_1234_5678;
        let mut input_trits = Vec::with_capacity(n);
        let mut recurrent_edges = Vec::with_capacity(n * 3);
        for _ in 0..n {
            let r = Self::splitmix64(&mut rng);
            let in_trit = match r % 3 {
                0 => -1i8,
                1 => 0i8,
                _ => 1i8,
            };
            input_trits.push(in_trit);
            for _ in 0..3 {
                let e = Self::splitmix64(&mut rng);
                let src = (e as usize) % n;
                let trit = if ((e >> 16) & 1) == 0 { 1i8 } else { -1i8 };
                recurrent_edges.push((src, trit));
            }
        }
        Self {
            size: n,
            leak_rate: alpha,
            input_trits,
            recurrent_edges,
            state: alloc::vec![0.0f32; n],
            scratch: alloc::vec![0.0f32; n],
        }
    }

    /// Advances the reservoir by one scalar temporal observation with zero heap allocations.
    pub fn step(&mut self, input: f32) -> &[f32] {
        // Spectral scaling factor for 3-fan-in ternary edges keeps the echo-state property (< 1.0).
        const REC_SCALE: f32 = 0.25;
        for i in 0..self.size {
            let mut acc = match self.input_trits[i] {
                1 => input,
                -1 => -input,
                _ => 0.0,
            };
            let base = i * 3;
            for k in 0..3 {
                let (src, trit) = self.recurrent_edges[base + k];
                let s = self.state[src];
                if trit > 0 {
                    acc += s * REC_SCALE;
                } else if trit < 0 {
                    acc -= s * REC_SCALE;
                }
            }
            // Fast smooth bounded activation in (-1, 1) without requiring `libm` in `no_std`:
            // x / (1 + |x|) is C1-smooth at 0 and strictly bounded.
            let act = acc / (1.0 + acc.abs());
            self.scratch[i] = (1.0 - self.leak_rate) * self.state[i] + self.leak_rate * act;
        }
        self.state.copy_from_slice(&self.scratch);
        &self.state
    }

    /// Evaluates a linear readout vector against the current reservoir state.
    pub fn predict_linear(&self, readout_weights: &[f32]) -> f32 {
        self.state
            .iter()
            .zip(readout_weights.iter())
            .map(|(s, w)| s * w)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn behavioral_cratification_distills_verified_patch_anchored_sequences_and_rejects_raw_coords()
    {
        let good_a = VerifiedCardStepTrace {
            ro_precondition_mask: 0b0011,
            anchor_patch_hash: 0xCAFE_BABE_0000_1111,
            card_id: "ui.open_bazaar_tab".to_string(),
            postcondition_delta_mask: 0b0100,
            elapsed_ms: 120,
            verified_success: true,
        };
        let good_b = VerifiedCardStepTrace {
            ro_precondition_mask: 0b0111,
            anchor_patch_hash: 0xCAFE_BABE_0000_2222,
            card_id: "ui.sort_by_price".to_string(),
            postcondition_delta_mask: 0b1000,
            elapsed_ms: 90,
            verified_success: true,
        };
        let raw_coord = VerifiedCardStepTrace {
            ro_precondition_mask: 1,
            anchor_patch_hash: 0,
            card_id: "Click(842, 419)".to_string(),
            postcondition_delta_mask: 1,
            elapsed_ms: 50,
            verified_success: true,
        };

        let traces = alloc::vec![
            good_a.clone(),
            good_b.clone(),
            raw_coord.clone(),
            raw_coord.clone(),
            good_a.clone(),
            good_b.clone(),
            good_a,
            good_b,
        ];
        let macros = cratify_verified_card_sequences(&traces, 2, 3);
        assert_eq!(macros.len(), 1);
        assert_eq!(macros[0].verified_repetitions, 3);
        assert_eq!(macros[0].net_postcondition_mask, 0b1100);
        assert_eq!(
            macros[0].member_card_ids,
            alloc::vec!["ui.open_bazaar_tab", "ui.sort_by_price"]
        );
    }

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
            "OpenInv",
            "ClickSlot",
            "CloseInv",
            "Walk",
            "OpenInv",
            "ClickSlot",
            "CloseInv",
            "Walk",
            "OpenInv",
            "ClickSlot",
            "CloseInv",
        ];
        let rules = mine_repeated_subdecks(&trace, 2);
        assert!(rules.len() >= 2);
        assert_eq!(rules[0].frequency, 3);
    }

    #[test]
    fn ternary_echo_state_reservoir_separates_temporal_sequences_deterministically() {
        let mut esn_a = TernaryEchoStateReservoir::new(16, 42, 0.35);
        let mut esn_b = TernaryEchoStateReservoir::new(16, 42, 0.35);

        let mut last_a = alloc::vec![0.0f32; 16];
        let mut last_b = alloc::vec![0.0f32; 16];
        for step in 0..8 {
            let in_a = 1.0f32;
            let in_b = if step % 2 == 0 { 1.0f32 } else { -1.0f32 };
            last_a.copy_from_slice(esn_a.step(in_a));
            last_b.copy_from_slice(esn_b.step(in_b));
        }

        assert!(last_a.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        assert!(last_b.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        let l1_diff: f32 = last_a
            .iter()
            .zip(last_b.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            l1_diff > 0.5,
            "distinct temporal streams must separate in reservoir state, got diff={l1_diff}"
        );

        let weights = alloc::vec![0.5f32; 16];
        let pred = esn_a.predict_linear(&weights);
        assert!(pred.is_finite());
    }
}
