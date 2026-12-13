//! `data_hub`: Compact Owner/Borrower seam kept for `core_seam_parity_v1.json` compatibility.
//! Live categorized 6-domain state (`Context`, `Knowledge`, `Intent`, `Resources`, `Actions`,
//! `Governance`) and topic-filtered pub/sub reside in [`crate::data_service`].

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.data.borrow-seam",
        inputs: &["clock", "grounding"],
        outputs: &["data-borrow", "request-verdict"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlannerTier {
    Reflex = 0,
    ShortTerm = 1,
    LongTerm = 2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierClockConfig {
    pub reflex_ms: f64,
    pub short_term_ms: f64,
    pub long_term_ms: f64,
    pub max_staleness_ms: f64,
}

impl Default for TierClockConfig {
    fn default() -> Self {
        Self {
            reflex_ms: 16.0,
            short_term_ms: 250.0,
            long_term_ms: 2000.0,
            max_staleness_ms: 5000.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DataBorrow {
    pub sequence: u64,
    pub transition_epoch: u64,
    pub observed_ms: f64,
    pub max_staleness_ms: f64,
    pub loading: bool,
    pub grounded: bool,
    pub location: Option<String>,
    pub energy_percent: Option<f64>,
    pub energy_regen_monitor_active: bool,
}

impl DataBorrow {
    pub fn is_stale(&self, now_ms: f64) -> bool {
        self.observed_ms <= 0.0 || (now_ms - self.observed_ms) > self.max_staleness_ms
    }

    pub fn can_act(&self, now_ms: f64, expected_epoch: u64) -> bool {
        !self.loading && self.transition_epoch == expected_epoch && !self.is_stale(now_ms)
    }
}

/// Per-tick fact/ROI acquisition cap (`PROP-FACTS-01` context budget).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextBudget {
    pub max_facts_per_tick: usize,
    pub max_roi_reads_per_tick: usize,
    pub max_staleness_ms: f64,
    pub require_provenance: bool,
}

impl Default for ContextBudget {
    fn default() -> Self {
        Self {
            // Threshold rationale: cap borrowed fact keys per 60 Hz frame to bound decision latency.
            max_facts_per_tick: 64,
            // Threshold rationale: foveated capture inspects only the active ROIs per tick.
            max_roi_reads_per_tick: 8,
            max_staleness_ms: TierClockConfig::default().max_staleness_ms,
            require_provenance: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextBudgetViolation {
    FactsExceeded { requested: usize, limit: usize },
    RoiReadsExceeded { requested: usize, limit: usize },
    StaleObservation,
    MissingProvenance,
}

impl ContextBudget {
    pub fn validate_request(
        &self,
        fact_count: usize,
        roi_reads: usize,
        age_ms: f64,
        has_provenance: bool,
    ) -> Result<(), ContextBudgetViolation> {
        if fact_count > self.max_facts_per_tick {
            return Err(ContextBudgetViolation::FactsExceeded {
                requested: fact_count,
                limit: self.max_facts_per_tick,
            });
        }
        if roi_reads > self.max_roi_reads_per_tick {
            return Err(ContextBudgetViolation::RoiReadsExceeded {
                requested: roi_reads,
                limit: self.max_roi_reads_per_tick,
            });
        }
        if !age_ms.is_finite() || age_ms < 0.0 || age_ms > self.max_staleness_ms {
            return Err(ContextBudgetViolation::StaleObservation);
        }
        if self.require_provenance && !has_provenance {
            return Err(ContextBudgetViolation::MissingProvenance);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct MaelstromDataHub {
    clock: TierClockConfig,
    sequence: u64,
    transition_epoch: u64,
    observed_ms: f64,
    loading: bool,
    grounded: bool,
    location: Option<String>,
    energy_percent: Option<f64>,
}

impl Default for MaelstromDataHub {
    fn default() -> Self {
        Self::new(TierClockConfig::default())
    }
}

impl MaelstromDataHub {
    pub fn new(clock: TierClockConfig) -> Self {
        Self {
            clock,
            sequence: 0,
            transition_epoch: 1,
            observed_ms: 0.0,
            loading: false,
            grounded: false,
            location: None,
            energy_percent: None,
        }
    }

    pub fn clock(&self) -> TierClockConfig {
        self.clock
    }

    pub fn energy_regen_monitor_active(&self) -> bool {
        self.energy_percent.is_none_or(|e| e < 100.0)
    }

    pub fn publish_loading_transition(&mut self, loading: bool, observed_ms: f64) -> DataBorrow {
        if loading != self.loading {
            self.transition_epoch += 1;
            if loading {
                self.grounded = false;
            }
        }
        self.loading = loading;
        self.observed_ms = self.observed_ms.max(observed_ms);
        self.sequence += 1;
        self.borrow()
    }

    pub fn publish_grounding(
        &mut self,
        epoch: u64,
        location: impl Into<String>,
        observed_ms: f64,
    ) -> Option<DataBorrow> {
        if epoch != self.transition_epoch || self.loading {
            return None;
        }
        self.grounded = true;
        self.location = Some(location.into());
        self.observed_ms = self.observed_ms.max(observed_ms);
        self.sequence += 1;
        Some(self.borrow())
    }

    pub fn update_energy_percent(
        &mut self,
        energy_percent: Option<f64>,
        observed_ms: f64,
    ) -> DataBorrow {
        self.energy_percent = energy_percent;
        self.observed_ms = self.observed_ms.max(observed_ms);
        self.sequence += 1;
        self.borrow()
    }

    pub fn borrow(&self) -> DataBorrow {
        DataBorrow {
            sequence: self.sequence,
            transition_epoch: self.transition_epoch,
            observed_ms: self.observed_ms,
            max_staleness_ms: self.clock.max_staleness_ms,
            loading: self.loading,
            grounded: self.grounded,
            location: self.location.clone(),
            energy_percent: self.energy_percent,
            energy_regen_monitor_active: self.energy_regen_monitor_active(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_hub_enforces_epoch_staleness_and_energy_quiet_suppression() {
        let mut hub = MaelstromDataHub::default();
        assert!(hub.energy_regen_monitor_active());

        // Enter loading -> epoch bumps, grounded cleared
        let b1 = hub.publish_loading_transition(true, 100.0);
        assert_eq!(b1.transition_epoch, 2);
        assert!(!b1.can_act(110.0, 2));

        // Stale epoch grounding is rejected
        assert!(hub.publish_grounding(1, "Commons", 120.0).is_none());

        // Exit loading -> epoch 3, ground succeeds, fresh borrow can act
        let b2 = hub.publish_loading_transition(false, 200.0);
        assert_eq!(b2.transition_epoch, 3);
        let b3 = hub.publish_grounding(3, "Commons", 210.0).unwrap();
        assert!(b3.grounded);
        assert!(b3.can_act(500.0, 3));
        assert!(!b3.can_act(10_000.0, 3)); // Past 5000ms MaxStalenessMs

        // Energy 100% puts regen monitor quiet; 85% wakes it back up
        let full = hub.update_energy_percent(Some(100.0), 600.0);
        assert!(!full.energy_regen_monitor_active);
        let used = hub.update_energy_percent(Some(85.0), 700.0);
        assert!(used.energy_regen_monitor_active);
    }

    #[test]
    fn context_budget_enforces_caps_freshness_and_provenance() {
        let budget = ContextBudget::default();
        assert!(budget.validate_request(16, 4, 250.0, true).is_ok());
        assert_eq!(
            budget.validate_request(128, 4, 250.0, true),
            Err(ContextBudgetViolation::FactsExceeded {
                requested: 128,
                limit: 64
            })
        );
        assert_eq!(
            budget.validate_request(8, 12, 250.0, true),
            Err(ContextBudgetViolation::RoiReadsExceeded {
                requested: 12,
                limit: 8
            })
        );
        assert_eq!(
            budget.validate_request(8, 2, 10_000.0, true),
            Err(ContextBudgetViolation::StaleObservation)
        );
        assert_eq!(
            budget.validate_request(8, 2, 250.0, false),
            Err(ContextBudgetViolation::MissingProvenance)
        );
    }
}
