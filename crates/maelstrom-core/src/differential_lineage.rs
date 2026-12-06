#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `differential_lineage`: Zero-dependency `±1` Differential Fact View, `O(Δ)` Counterfactual
//! `What-If` Evaluator, and Time-Travel Decision-Flip Attribution (`PROP-SCORE-01`, `PROP-FACTS-01`,
//! `PROP-FNREQ-01`).
//!
//! # Architecture & Invariants
//! - **Differential Multiset Updates (`diff ∈ {-1, +1}`):** Fact mutations enter [`DifferentialFactView`]
//!   as explicit retraction (`-1`) + assertion (`+1`) pairs carrying `revision_ts_ms` and
//!   `observation_id` provenance (`Z`-set discipline without pulling external `timely` thread pools).
//! - **Incremental Predicate Maintenance (`O(|affected_rules|)`):** Registered [`FactPredicateRule`]s
//!   are indexed by `fact_key` so updating one fact re-evaluates *only* predicates watching that key.
//! - **Time-Travel Flip Attribution & Zero-Mutation Counterfactuals:**
//!   - [`DifferentialFactView::trace_rule_flip_at_or_before`] scans the bounded `±1` delta log to
//!     pinpoint the exact `observation_id` and scalar change that flipped a rule's eligibility.
//!   - [`DifferentialFactView::evaluate_counterfactual`] injects temporary `What-If` deltas (e.g.,
//!     *"what if mana drops by 25%?"*) and returns only `newly_enabled_rules` / `newly_disabled_rules`
//!     without mutating committed runtime truth.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.facts.differential-view",
        inputs: &["fact-deltas", "rules"],
        outputs: &["rule-satisfaction", "counterfactual-diff"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Default bounded capacity (`2,048` delta tuples) retained for time-travel attribution.
pub const DEFAULT_DELTA_LOG_CAPACITY: usize = 2_048;

/// Fixed-point `Q16.16` scale (`65,536` = `1.0`) for deterministic scalar facts.
pub const FACT_Q16_ONE: i32 = 65_536;

/// One signed differential update (`diff` = `+1` assertion or `-1` retraction) in the fact log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactDeltaRecord {
    /// Monotonic timestamp (`ms`) when this delta was recorded.
    pub revision_ts_ms: u64,
    /// Provenance observation ID that produced this delta.
    pub observation_id: String,
    /// Canonical fact key (e.g., `"vital.mana_ratio"`, `"combat.pips"`).
    pub fact_key: String,
    /// Fixed-point `Q16.16` scalar value asserted (`+1`) or retracted (`-1`).
    pub value_q16: i32,
    /// Differential multiplicity (`+1` added, `-1` retracted).
    pub diff: i8,
}

/// Range predicate watching one `fact_key` (`min_q16 <= value_q16 <= max_q16`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactPredicateRule {
    /// Unique symbolic rule/card precondition ID (e.g., `"card.meteor_strike.mana_ok"`).
    pub rule_id: String,
    /// Watched canonical fact key.
    pub fact_key: String,
    /// Inclusive lower bound in `Q16.16`.
    pub min_q16: i32,
    /// Inclusive upper bound in `Q16.16`.
    pub max_q16: i32,
}

impl FactPredicateRule {
    /// Evaluates whether `val_q16` satisfies `[min_q16, max_q16]`.
    #[inline]
    #[must_use]
    pub const fn matches(&self, val_q16: i32) -> bool {
        val_q16 >= self.min_q16 && val_q16 <= self.max_q16
    }
}

/// Hypothetical `What-If` scalar delta applied during [`DifferentialFactView::evaluate_counterfactual`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HypotheticalFactDelta {
    /// Target canonical fact key.
    pub fact_key: String,
    /// Additive `Q16.16` delta (`-16384` = `-0.25`) applied to the current committed value.
    pub delta_q16: i32,
}

/// Incremental diff of predicate eligibilities produced by a counterfactual `What-If` query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterfactualViewDiff {
    /// Rules that were `false` in committed state and became `true` under the hypothetical delta.
    pub newly_enabled_rules: Vec<String>,
    /// Rules that were `true` in committed state and became `false` under the hypothetical delta.
    pub newly_disabled_rules: Vec<String>,
    /// Count of rules evaluated (`O(affected_keys)` rather than total rule count).
    pub evaluated_rule_count: usize,
}

/// Exact causal attribution identifying which observation flipped a [`FactPredicateRule`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleFlipAttribution {
    /// Queried `rule_id`.
    pub rule_id: String,
    /// Timestamp (`ms`) of the causal fact mutation.
    pub flipped_at_ms: u64,
    /// Provenance `observation_id` responsible for the flip.
    pub observation_id: String,
    /// Mutated `fact_key`.
    pub fact_key: String,
    /// Previous `Q16.16` value (`None` if first assertion).
    pub previous_value_q16: Option<i32>,
    /// New `Q16.16` value asserted at `flipped_at_ms`.
    pub new_value_q16: i32,
    /// Resulting boolean satisfaction state after the flip.
    pub satisfied_after: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FlipEvent {
    attribution: RuleFlipAttribution,
}

/// Reactive, bounded-memory `±1` Differential Fact View with `O(Δ)` counterfactuals & time-travel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DifferentialFactView {
    max_delta_capacity: usize,
    current_facts_q16: BTreeMap<String, i32>,
    rules: BTreeMap<String, FactPredicateRule>,
    rules_by_fact: BTreeMap<String, Vec<String>>,
    rule_states: BTreeMap<String, bool>,
    delta_log: VecDeque<FactDeltaRecord>,
    flip_history: VecDeque<FlipEvent>,
}

impl Default for DifferentialFactView {
    fn default() -> Self {
        Self::new(DEFAULT_DELTA_LOG_CAPACITY)
    }
}

impl DifferentialFactView {
    /// Discard observations and decisions from the previous target, retaining configured rules.
    pub fn clear_observations(&mut self) {
        self.current_facts_q16.clear();
        self.rule_states.clear();
        self.delta_log.clear();
        self.flip_history.clear();
    }

    /// Creates an empty [`DifferentialFactView`] retaining up to `max_delta_capacity` tuples.
    #[must_use]
    pub fn new(max_delta_capacity: usize) -> Self {
        Self {
            max_delta_capacity: max_delta_capacity.max(16),
            current_facts_q16: BTreeMap::new(),
            rules: BTreeMap::new(),
            rules_by_fact: BTreeMap::new(),
            rule_states: BTreeMap::new(),
            delta_log: VecDeque::new(),
            flip_history: VecDeque::new(),
        }
    }

    /// Registers or updates an incremental [`FactPredicateRule`] and evaluates its initial state.
    pub fn register_rule(&mut self, rule: FactPredicateRule) {
        let initial_satisfied = self
            .current_facts_q16
            .get(&rule.fact_key)
            .is_some_and(|&v| rule.matches(v));
        let entry = self.rules_by_fact.entry(rule.fact_key.clone()).or_default();
        if !entry.iter().any(|id| id == &rule.rule_id) {
            entry.push(rule.rule_id.clone());
        }
        self.rule_states
            .insert(rule.rule_id.clone(), initial_satisfied);
        self.rules.insert(rule.rule_id.clone(), rule);
    }

    /// Commits a new scalar observation `(fact_key, new_value_q16)` at `revision_ts_ms`, emitting
    /// `-1` retraction (if changed) + `+1` assertion tuples and incrementally updating *only*
    /// rules watching `fact_key`. Returns the IDs of rules whose truth value flipped.
    pub fn upsert_fact(
        &mut self,
        revision_ts_ms: u64,
        observation_id: impl Into<String>,
        fact_key: impl Into<String>,
        new_value_q16: i32,
    ) -> Vec<String> {
        let obs_id = observation_id.into();
        let key = fact_key.into();
        let prev = self.current_facts_q16.insert(key.clone(), new_value_q16);
        if prev == Some(new_value_q16) {
            return Vec::new();
        }

        if let Some(old_val) = prev {
            self.push_delta(FactDeltaRecord {
                revision_ts_ms,
                observation_id: obs_id.clone(),
                fact_key: key.clone(),
                value_q16: old_val,
                diff: -1,
            });
        }
        self.push_delta(FactDeltaRecord {
            revision_ts_ms,
            observation_id: obs_id.clone(),
            fact_key: key.clone(),
            value_q16: new_value_q16,
            diff: 1,
        });

        let mut flipped = Vec::new();
        if let Some(rule_ids) = self.rules_by_fact.get(&key) {
            for rule_id in rule_ids {
                if let Some(rule) = self.rules.get(rule_id) {
                    let next_sat = rule.matches(new_value_q16);
                    let was_sat = self
                        .rule_states
                        .insert(rule_id.clone(), next_sat)
                        .unwrap_or(false);
                    if next_sat != was_sat || prev.is_none() {
                        if next_sat != was_sat {
                            flipped.push(rule_id.clone());
                        }
                        if self.flip_history.len() >= self.max_delta_capacity {
                            let _ = self.flip_history.pop_front();
                        }
                        self.flip_history.push_back(FlipEvent {
                            attribution: RuleFlipAttribution {
                                rule_id: rule_id.clone(),
                                flipped_at_ms: revision_ts_ms,
                                observation_id: obs_id.clone(),
                                fact_key: key.clone(),
                                previous_value_q16: prev,
                                new_value_q16,
                                satisfied_after: next_sat,
                            },
                        });
                    }
                }
            }
        }
        flipped
    }

    /// Queries Whether `rule_id` is currently satisfied in `O(log R)`.
    #[must_use]
    pub fn is_rule_satisfied(&self, rule_id: &str) -> bool {
        self.rule_states.get(rule_id).copied().unwrap_or(false)
    }

    /// Time-travel lineage query (`O(Δ)`): returns the most recent observation at or before
    /// `at_or_before_ms` that set or flipped `rule_id`.
    #[must_use]
    pub fn trace_rule_flip_at_or_before(
        &self,
        rule_id: &str,
        at_or_before_ms: u64,
    ) -> Option<&RuleFlipAttribution> {
        self.flip_history
            .iter()
            .rev()
            .find(|ev| {
                ev.attribution.rule_id == rule_id && ev.attribution.flipped_at_ms <= at_or_before_ms
            })
            .map(|ev| &ev.attribution)
    }

    /// Evaluates hypothetical `What-If` deltas in `O(|affected_rules|)` without mutating state.
    #[must_use]
    pub fn evaluate_counterfactual(
        &self,
        hypothetical_deltas: &[HypotheticalFactDelta],
    ) -> CounterfactualViewDiff {
        let mut overrides: BTreeMap<&str, i32> = BTreeMap::new();
        for hd in hypothetical_deltas {
            let base = overrides
                .get(hd.fact_key.as_str())
                .copied()
                .or_else(|| self.current_facts_q16.get(&hd.fact_key).copied())
                .unwrap_or(0);
            overrides.insert(hd.fact_key.as_str(), base.saturating_add(hd.delta_q16));
        }

        let mut newly_enabled = Vec::new();
        let mut newly_disabled = Vec::new();
        let mut evaluated_count = 0usize;

        for (fact_key, hypo_val) in overrides {
            if let Some(rule_ids) = self.rules_by_fact.get(fact_key) {
                for rule_id in rule_ids {
                    if let Some(rule) = self.rules.get(rule_id) {
                        evaluated_count += 1;
                        let committed = self.is_rule_satisfied(rule_id);
                        let hypo_sat = rule.matches(hypo_val);
                        if !committed && hypo_sat {
                            newly_enabled.push(rule_id.clone());
                        } else if committed && !hypo_sat {
                            newly_disabled.push(rule_id.clone());
                        }
                    }
                }
            }
        }

        CounterfactualViewDiff {
            newly_enabled_rules: newly_enabled,
            newly_disabled_rules: newly_disabled,
            evaluated_rule_count: evaluated_count,
        }
    }

    /// Number of retained `±1` `FactDeltaRecord` tuples in the bounded log.
    #[must_use]
    pub fn delta_log_len(&self) -> usize {
        self.delta_log.len()
    }

    fn push_delta(&mut self, rec: FactDeltaRecord) {
        if self.delta_log.len() >= self.max_delta_capacity {
            let _ = self.delta_log.pop_front();
        }
        self.delta_log.push_back(rec);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differential_view_tracks_time_travel_flips_and_o_delta_counterfactuals() {
        let mut view = DifferentialFactView::new(128);
        // Rule 1: Castable when mana >= 0.40 (26,214 Q16)
        view.register_rule(FactPredicateRule {
            rule_id: String::from("card.meteor.castable"),
            fact_key: String::from("vital.mana_ratio"),
            min_q16: 26_214,
            max_q16: FACT_Q16_ONE,
        });
        // Rule 2: Drink potion when mana <= 0.20 (13,107 Q16)
        view.register_rule(FactPredicateRule {
            rule_id: String::from("card.potion.drink"),
            fact_key: String::from("vital.mana_ratio"),
            min_q16: 0,
            max_q16: 13_107,
        });
        // Unrelated Rule 3 on health (must NOT be touched during mana counterfactual!)
        view.register_rule(FactPredicateRule {
            rule_id: String::from("card.heal.urgent"),
            fact_key: String::from("vital.health_ratio"),
            min_q16: 0,
            max_q16: 16_384,
        });

        // t=1000ms: mana = 0.50 (32,768) -> meteor enabled
        let f1 = view.upsert_fact(1000, "obs-100", "vital.mana_ratio", 32_768);
        assert_eq!(f1, alloc::vec!["card.meteor.castable"]);
        assert!(view.is_rule_satisfied("card.meteor.castable"));

        // Counterfactual What-If: what if mana drops by 0.35 (-22,938 -> 9,830 ≈ 0.15)?
        let cf = view.evaluate_counterfactual(&[HypotheticalFactDelta {
            fact_key: String::from("vital.mana_ratio"),
            delta_q16: -22_938,
        }]);
        assert_eq!(cf.evaluated_rule_count, 2); // Health rule untouched!
        assert_eq!(cf.newly_disabled_rules, alloc::vec!["card.meteor.castable"]);
        assert_eq!(cf.newly_enabled_rules, alloc::vec!["card.potion.drink"]);
        // Committed truth remained unchanged!
        assert!(view.is_rule_satisfied("card.meteor.castable"));

        // t=2400ms: actual observation drops mana to 0.15 (9,830)
        let f2 = view.upsert_fact(2400, "obs-240", "vital.mana_ratio", 9_830);
        assert_eq!(f2.len(), 2);

        // Time-travel query: which observation disabled `card.meteor.castable` at or before t=5000ms?
        let attr = view
            .trace_rule_flip_at_or_before("card.meteor.castable", 5000)
            .expect("flip attribution");
        assert_eq!(attr.observation_id, "obs-240");
        assert_eq!(attr.flipped_at_ms, 2400);
        assert!(!attr.satisfied_after);

        // And at t=1500ms (before obs-240), `obs-100` was the active attribution!
        let earlier = view
            .trace_rule_flip_at_or_before("card.meteor.castable", 1500)
            .expect("earlier attribution");
        assert_eq!(earlier.observation_id, "obs-100");
        assert!(earlier.satisfied_after);
    }
}
