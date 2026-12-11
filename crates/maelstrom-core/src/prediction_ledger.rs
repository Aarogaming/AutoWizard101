#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `prediction_ledger`: committed predictions about skeleton tags, scored against what then
//! happened, with each predictor's skill separated from luck (`PROP-PREDICTION-LEDGER-01`).
//!
//! The loop, in order:
//! 1. **Commit.** A predictor states a yes/no [`TagEvent`] about one tag over a horizon, with a
//!    probability and the evidence it used. [`PredictionLedger::commit`] stamps a commitment
//!    hash over those fields before the outcome exists, so a prediction cannot be rewritten
//!    afterwards. At most `capacity` predictions are open at once.
//! 2. **Resolve.** [`PredictionLedger::resolve`] evaluates each prediction whose deadline has
//!    passed on the tag table and scores it with the Brier score `(p - y)^2` (0 best, 1 worst).
//! 3. **Skill, not luck.** Each prediction is also scored for two baselines fixed at commit
//!    time: *persistence* (the event's state at commit continues) and the *base rate* of that
//!    tag and event so far. A predictor is [`SkillStatus::Skilled`] only after
//!    `min_samples` and when its mean improvement over *each* baseline, minus two standard
//!    errors, is above zero (about 97.7 % one-sided); until then a right answer is
//!    [`SkillStatus::Unproven`], since luck cannot be ruled out.
//! 4. **Credit and trust.** Every `basis` entry a prediction cites gathers that prediction's
//!    skill, so the report says which evidence earned the hits. [`PredictionLedger::trust`]
//!    is 0 unless the predictor is `Skilled`.
//! 5. **Capacity.** [`PredictionLedger::adapt_capacity`] raises the open limit by one (from 4,
//!    up to a cap) when predictions were refused for lack of room, the caller reports spare
//!    scan time, and every proven predictor is calibrated; it lowers it when time is short or
//!    calibration slips.
//!
//! Two host seams:
//! - **Calibrate trials.** [`PredictionLedger::expect_trial`] commits a key's expected
//!   effects before the press (from `FunctionConditions::effect_predictions`);
//!   [`PredictionLedger::grade_trial`] turns them into an [`ExpectationVerdict`], and
//!   [`ExpectationVerdict::counts_as_pass`] combines it with the visual grader: a missed
//!   expectation fails the trial, so a binding is not promoted on a screen that merely moved.
//! - **The deck host's tick.** [`PredictionLedger::tick`] resolves, adjusts capacity and
//!   reports a [`Surprise`] when a `Skilled` predictor gave what happened at most 5 %.
//!
//! A measure and a proposer only: it sends no input, grants no permission and changes no
//! binding status. Every table is bounded; an over-limit request is refused, not grown.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::tag_db::TagDatabase;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.predict.prediction-ledger",
        inputs: &["skeleton-tags", "predictions"],
        outputs: &["prediction-scores", "predictor-trust"],
        subscribes: &[DataTopic::Governance],
        publishes: &[DataTopic::Governance],
    }],
    calls: &[],
};

/// Longest horizon a prediction may name (10 minutes): past that the ledger would hold
/// entries across sessions, and the outcome would say little about the evidence cited.
pub const MAX_HORIZON_MS: u64 = 10 * 60 * 1000;
/// Persistence baseline confidence: it predicts the state at commit continues with this
/// probability. Not 1.0, so the baseline is a fair opponent rather than a strawman that loses
/// everything on its first miss.
pub const PERSISTENCE_P: f64 = 0.9;
/// Bounds on the ledger's tables (predictors, base-rate keys, basis entries). Far above any
/// pack's tag count, small enough that a runaway caller cannot grow memory without limit.
pub const MAX_PREDICTORS: usize = 256;
/// See [`MAX_PREDICTORS`].
pub const MAX_TRACKED_KEYS: usize = 4096;
/// Most `basis` entries one prediction may cite.
pub const MAX_BASIS: usize = 16;
/// Calibration bins for the expected calibration error (deciles of probability).
const BINS: usize = 10;

/// A yes/no event about one tag, evaluated at the prediction's deadline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TagEvent {
    /// The tag is present and at least this value.
    AtLeast(f64),
    /// The tag is present and at most this value.
    AtMost(f64),
    /// The tag is present.
    Present,
    /// The tag is absent.
    Absent,
    /// The tag's value (or presence) differs from what it was at commit.
    Changes,
}

impl TagEvent {
    /// Whether the event holds for `now`, given the value at commit.
    #[must_use]
    pub fn holds(&self, now: Option<f64>, at_commit: Option<f64>) -> bool {
        match *self {
            Self::AtLeast(t) => now.is_some_and(|v| v >= t),
            Self::AtMost(t) => now.is_some_and(|v| v <= t),
            Self::Present => now.is_some(),
            Self::Absent => now.is_none(),
            Self::Changes => now != at_commit,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::AtLeast(t) => format!(">={t}"),
            Self::AtMost(t) => format!("<={t}"),
            Self::Present => String::from("present"),
            Self::Absent => String::from("absent"),
            Self::Changes => String::from("changes"),
        }
    }
}

/// What a predictor commits to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PredictionRequest {
    /// Who predicts (`"markov.transitions"`, `"w101.combat.win_model"`).
    pub predictor: String,
    /// The tag the event is about (`"/ui/hud/health#obs.vital.health_ratio"`).
    pub tag: String,
    /// The event.
    pub event: TagEvent,
    /// How long after commit the event is evaluated.
    pub horizon_ms: u64,
    /// Probability the event holds at the deadline, in `[0, 1]`.
    pub probability: f64,
    /// Evidence or pattern the predictor used (`"stage=6"`, `"rule:vitals_exit"`).
    #[serde(default)]
    pub basis: Vec<String>,
}

/// A prediction the ledger accepted, with its baselines and commitment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommittedPrediction {
    /// Ledger-assigned id, increasing.
    pub id: u64,
    /// The request as committed.
    pub request: PredictionRequest,
    /// Commit time.
    pub made_at_ms: u64,
    /// When it is evaluated.
    pub deadline_ms: u64,
    /// The tag's value at commit (`None`: absent).
    pub value_at_commit: Option<f64>,
    /// Persistence baseline probability.
    pub persistence_p: f64,
    /// Base-rate baseline probability.
    pub base_rate_p: f64,
    /// FNV-1a 64 over the canonical fields: shows a stored prediction was not edited after
    /// commit. Not cryptographic; it guards against accidental rewrites, not an adversary.
    pub commitment: u64,
}

/// A scored prediction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedPrediction {
    /// What was committed.
    pub prediction: CommittedPrediction,
    /// Whether the event held at the deadline.
    pub outcome: bool,
    /// The predictor's Brier score.
    pub brier: f64,
    /// The persistence baseline's Brier score.
    pub persistence_brier: f64,
    /// The base-rate baseline's Brier score.
    pub base_rate_brier: f64,
    /// Improvement over whichever baseline scored better on this one prediction. A strict,
    /// per-prediction view used for evidence credit; the skill verdict uses each baseline's
    /// whole-record mean instead.
    pub skill: f64,
}

/// Why a commit was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LedgerError {
    /// `capacity` predictions are already open.
    AtCapacity,
    /// A field is out of range or empty.
    Invalid(String),
    /// [`MAX_PREDICTORS`] distinct predictors already exist.
    TooManyPredictors,
}

/// Whether a predictor's record shows skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillStatus {
    /// Too few samples, or the improvement is within noise: luck not ruled out.
    Unproven,
    /// Beats both baselines, each beyond two standard errors.
    Skilled,
    /// Worse than either baseline beyond two standard errors.
    Worse,
}

/// Ledger limits and thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LedgerConfig {
    /// Starting and smallest open-prediction limit.
    pub min_capacity: usize,
    /// Largest open-prediction limit.
    pub max_capacity: usize,
    /// Resolved predictions before a predictor can be judged.
    pub min_samples: u32,
    /// Mean Brier score at or below which a proven predictor counts as calibrated. 0.2 sits
    /// between a perfect score (0) and an always-0.5 guess (0.25).
    pub calibrated_brier: f64,
    /// Spare scan-time fraction needed to grow capacity.
    pub grow_headroom: f64,
    /// Spare scan-time fraction below which capacity shrinks.
    pub shrink_headroom: f64,
}

impl Default for LedgerConfig {
    fn default() -> Self {
        Self {
            min_capacity: 4,
            max_capacity: 32,
            min_samples: 30,
            calibrated_brier: 0.2,
            grow_headroom: 0.5,
            shrink_headroom: 0.2,
        }
    }
}

/// Running sum and sum of squares of one per-prediction difference, for a mean and its
/// standard error.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
struct Moments {
    sum: f64,
    sq_sum: f64,
}

impl Moments {
    fn push(&mut self, x: f64) {
        self.sum += x;
        self.sq_sum += x * x;
    }

    /// `+1` significantly above zero, `-1` significantly below, `0` within noise: the mean
    /// against two standard errors (about 97.7 % one-sided under a normal approximation).
    fn sign(&self, n: u32) -> i8 {
        let nf = f64::from(n);
        let mean = self.sum / nf;
        let var = ((self.sq_sum - nf * mean * mean) / (nf - 1.0)).max(0.0);
        let se = (var / nf).sqrt();
        if mean - 2.0 * se > 0.0 {
            1
        } else if mean + 2.0 * se < 0.0 {
            -1
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct PredictorStats {
    n: u32,
    brier_sum: f64,
    /// Baseline Brier minus the predictor's, per baseline. Kept apart so the predictor must
    /// beat each baseline over its whole record; picking the better baseline per prediction
    /// would let the baseline choose its best case after seeing the outcome.
    vs_persistence: Moments,
    vs_base_rate: Moments,
    /// Per probability decile: (count, sum of p, sum of outcomes).
    bins: [(u32, f64, f64); BINS],
}

impl PredictorStats {
    fn mean_brier(&self) -> Option<f64> {
        (self.n > 0).then(|| self.brier_sum / f64::from(self.n))
    }

    /// Mean improvement over the harder of the two baselines.
    fn mean_skill(&self) -> Option<f64> {
        (self.n > 0).then(|| {
            let n = f64::from(self.n);
            (self.vs_persistence.sum / n).min(self.vs_base_rate.sum / n)
        })
    }

    fn status(&self, min_samples: u32) -> SkillStatus {
        if self.n < min_samples.max(2) {
            return SkillStatus::Unproven;
        }
        match (
            self.vs_persistence.sign(self.n),
            self.vs_base_rate.sign(self.n),
        ) {
            (1, 1) => SkillStatus::Skilled,
            (-1, _) | (_, -1) => SkillStatus::Worse,
            _ => SkillStatus::Unproven,
        }
    }

    fn calibration_error(&self) -> Option<f64> {
        if self.n == 0 {
            return None;
        }
        let total = f64::from(self.n);
        Some(
            self.bins
                .iter()
                .filter(|(c, _, _)| *c > 0)
                .map(|(c, p, y)| {
                    let c = f64::from(*c);
                    (c / total) * ((p / c) - (y / c)).abs()
                })
                .sum(),
        )
    }
}

/// One predictor's line in a [`LedgerReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PredictorReport {
    /// Predictor id.
    pub predictor: String,
    /// Resolved predictions.
    pub resolved: u32,
    /// Mean Brier score.
    pub mean_brier: f64,
    /// Mean improvement over the harder of the two baselines.
    pub mean_skill: f64,
    /// Expected calibration error (0 is perfectly calibrated).
    pub calibration_error: f64,
    /// Skill verdict.
    pub status: SkillStatus,
    /// Weight a consumer may give it.
    pub trust: f64,
}

/// One `basis` entry's accumulated credit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BasisCredit {
    /// The evidence string.
    pub basis: String,
    /// Resolved predictions that cited it.
    pub cited: u32,
    /// Sum of their skill.
    pub skill_sum: f64,
}

/// Snapshot of the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerReport {
    /// Current open-prediction limit.
    pub capacity: usize,
    /// Predictions awaiting their deadline.
    pub open: usize,
    /// Commits refused for lack of room since the last capacity change.
    pub refused_at_capacity: u32,
    /// Per-predictor records.
    pub predictors: Vec<PredictorReport>,
    /// Per-evidence credit, highest total skill first.
    pub basis: Vec<BasisCredit>,
}

/// The ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PredictionLedger {
    config: LedgerConfig,
    capacity: usize,
    next_id: u64,
    open: Vec<CommittedPrediction>,
    refused_at_capacity: u32,
    predictors: BTreeMap<String, PredictorStats>,
    /// `tag|event` → (outcomes held, resolved).
    base_rates: BTreeMap<String, (u32, u32)>,
    basis_credit: BTreeMap<String, (u32, f64)>,
}

impl Default for PredictionLedger {
    fn default() -> Self {
        Self::new(LedgerConfig::default())
    }
}

fn fnv1a(parts: &[&[u8]]) -> u64 {
    // FNV-1a 64-bit offset basis and prime (Fowler/Noll/Vo reference values).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in part.iter().chain(b"\x1f") {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

impl PredictionLedger {
    /// An empty ledger with `config` (capacity starts at `min_capacity`, at least 1).
    #[must_use]
    pub fn new(config: LedgerConfig) -> Self {
        let min = config.min_capacity.max(1);
        Self {
            config: LedgerConfig {
                min_capacity: min,
                max_capacity: config.max_capacity.max(min),
                ..config
            },
            capacity: min,
            next_id: 1,
            open: Vec::new(),
            refused_at_capacity: 0,
            predictors: BTreeMap::new(),
            base_rates: BTreeMap::new(),
            basis_credit: BTreeMap::new(),
        }
    }

    /// Current open-prediction limit.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Predictions awaiting their deadline.
    #[must_use]
    pub fn open(&self) -> &[CommittedPrediction] {
        &self.open
    }

    /// The commitment hash of `p`'s canonical fields; equals `p.commitment` unless edited.
    #[must_use]
    pub fn commitment_of(p: &CommittedPrediction) -> u64 {
        let r = &p.request;
        let mut parts: Vec<Vec<u8>> = Vec::new();
        parts.push(r.predictor.as_bytes().to_vec());
        parts.push(r.tag.as_bytes().to_vec());
        parts.push(r.event.key().into_bytes());
        parts.push(r.horizon_ms.to_le_bytes().to_vec());
        parts.push(r.probability.to_bits().to_le_bytes().to_vec());
        parts.push(p.made_at_ms.to_le_bytes().to_vec());
        parts.push(format!("{:?}", p.value_at_commit.map(f64::to_bits)).into_bytes());
        for b in &r.basis {
            parts.push(b.as_bytes().to_vec());
        }
        let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
        fnv1a(&refs)
    }

    /// Commits `req` at `now_ms`, reading the tag's current value from `tags`.
    pub fn commit(
        &mut self,
        req: PredictionRequest,
        now_ms: u64,
        tags: &TagDatabase,
    ) -> Result<u64, LedgerError> {
        if req.predictor.trim().is_empty() || req.tag.trim().is_empty() {
            return Err(LedgerError::Invalid("empty predictor or tag".into()));
        }
        if !(req.probability.is_finite() && (0.0..=1.0).contains(&req.probability)) {
            return Err(LedgerError::Invalid(format!(
                "probability {} outside [0, 1]",
                req.probability
            )));
        }
        if req.horizon_ms == 0 || req.horizon_ms > MAX_HORIZON_MS {
            return Err(LedgerError::Invalid(format!(
                "horizon {} ms outside 1..={MAX_HORIZON_MS}",
                req.horizon_ms
            )));
        }
        if req.basis.len() > MAX_BASIS {
            return Err(LedgerError::Invalid(format!(
                "more than {MAX_BASIS} basis entries"
            )));
        }
        if let TagEvent::AtLeast(t) | TagEvent::AtMost(t) = req.event {
            if !t.is_finite() {
                return Err(LedgerError::Invalid("non-finite threshold".into()));
            }
        }
        if !self.predictors.contains_key(&req.predictor) && self.predictors.len() >= MAX_PREDICTORS
        {
            return Err(LedgerError::TooManyPredictors);
        }
        if self.open.len() >= self.capacity {
            self.refused_at_capacity = self.refused_at_capacity.saturating_add(1);
            return Err(LedgerError::AtCapacity);
        }
        let value_at_commit = tags.raw_tags().get(&req.tag).copied();
        let persists = req.event.holds(value_at_commit, value_at_commit);
        let persistence_p = if persists {
            PERSISTENCE_P
        } else {
            1.0 - PERSISTENCE_P
        };
        // Laplace rule of succession: (held + 1) / (resolved + 2), so an unseen key is 0.5.
        let (held, total) = self
            .base_rates
            .get(&format!("{}|{}", req.tag, req.event.key()))
            .copied()
            .unwrap_or((0, 0));
        let base_rate_p = (f64::from(held) + 1.0) / (f64::from(total) + 2.0);
        let mut p = CommittedPrediction {
            id: self.next_id,
            deadline_ms: now_ms.saturating_add(req.horizon_ms),
            request: req,
            made_at_ms: now_ms,
            value_at_commit,
            persistence_p,
            base_rate_p,
            commitment: 0,
        };
        p.commitment = Self::commitment_of(&p);
        self.next_id += 1;
        self.predictors
            .entry(p.request.predictor.clone())
            .or_default();
        let id = p.id;
        self.open.push(p);
        Ok(id)
    }

    /// Scores every open prediction whose deadline is at or before `now_ms`.
    pub fn resolve(&mut self, now_ms: u64, tags: &TagDatabase) -> Vec<ResolvedPrediction> {
        let (due, still_open): (Vec<_>, Vec<_>) = core::mem::take(&mut self.open)
            .into_iter()
            .partition(|p| p.deadline_ms <= now_ms);
        self.open = still_open;
        let mut out = Vec::with_capacity(due.len());
        for p in due {
            let now = tags.raw_tags().get(&p.request.tag).copied();
            let outcome = p.request.event.holds(now, p.value_at_commit);
            let y = if outcome { 1.0 } else { 0.0 };
            let brier = (p.request.probability - y).powi(2);
            let persistence_brier = (p.persistence_p - y).powi(2);
            let base_rate_brier = (p.base_rate_p - y).powi(2);
            let skill = persistence_brier.min(base_rate_brier) - brier;

            let key = format!("{}|{}", p.request.tag, p.request.event.key());
            if self.base_rates.contains_key(&key) || self.base_rates.len() < MAX_TRACKED_KEYS {
                let e = self.base_rates.entry(key).or_insert((0, 0));
                e.0 += u32::from(outcome);
                e.1 += 1;
            }
            if let Some(s) = self.predictors.get_mut(&p.request.predictor) {
                s.n += 1;
                s.brier_sum += brier;
                s.vs_persistence.push(persistence_brier - brier);
                s.vs_base_rate.push(base_rate_brier - brier);
                // p = 1.0 falls in the top decile.
                let bin = ((p.request.probability * BINS as f64) as usize).min(BINS - 1);
                s.bins[bin].0 += 1;
                s.bins[bin].1 += p.request.probability;
                s.bins[bin].2 += y;
            }
            for b in &p.request.basis {
                if self.basis_credit.contains_key(b) || self.basis_credit.len() < MAX_TRACKED_KEYS {
                    let e = self.basis_credit.entry(b.clone()).or_insert((0, 0.0));
                    e.0 += 1;
                    e.1 += skill;
                }
            }
            out.push(ResolvedPrediction {
                prediction: p,
                outcome,
                brier,
                persistence_brier,
                base_rate_brier,
                skill,
            });
        }
        out
    }

    /// The predictor's skill verdict.
    #[must_use]
    pub fn status(&self, predictor: &str) -> SkillStatus {
        self.predictors
            .get(predictor)
            .map_or(SkillStatus::Unproven, |s| s.status(self.config.min_samples))
    }

    /// Weight a consumer may give `predictor`: 0 unless `Skilled`, else its mean skill.
    #[must_use]
    pub fn trust(&self, predictor: &str) -> f64 {
        match self.predictors.get(predictor) {
            Some(s) if s.status(self.config.min_samples) == SkillStatus::Skilled => {
                s.mean_skill().unwrap_or(0.0).max(0.0)
            }
            _ => 0.0,
        }
    }

    /// Adjusts capacity from the caller's spare scan-time fraction (`0.0..=1.0`); returns it.
    pub fn adapt_capacity(&mut self, headroom: f64) -> usize {
        let min_samples = self.config.min_samples;
        let calibrated = self.predictors.values().all(|s| {
            s.n < min_samples
                || s.mean_brier()
                    .is_some_and(|b| b <= self.config.calibrated_brier)
        });
        let before = self.capacity;
        if !headroom.is_finite() || headroom < self.config.shrink_headroom || !calibrated {
            self.capacity = self
                .capacity
                .saturating_sub(1)
                .max(self.config.min_capacity);
        } else if headroom >= self.config.grow_headroom && self.refused_at_capacity > 0 {
            self.capacity = (self.capacity + 1).min(self.config.max_capacity);
        }
        if self.capacity != before {
            self.refused_at_capacity = 0;
        }
        self.capacity
    }

    /// Snapshot for receipts and the Studio.
    #[must_use]
    pub fn report(&self) -> LedgerReport {
        let predictors = self
            .predictors
            .iter()
            .map(|(id, s)| PredictorReport {
                predictor: id.clone(),
                resolved: s.n,
                mean_brier: s.mean_brier().unwrap_or(0.0),
                mean_skill: s.mean_skill().unwrap_or(0.0),
                calibration_error: s.calibration_error().unwrap_or(0.0),
                status: s.status(self.config.min_samples),
                trust: self.trust(id),
            })
            .collect();
        let mut basis: Vec<BasisCredit> = self
            .basis_credit
            .iter()
            .map(|(b, (n, sk))| BasisCredit {
                basis: b.clone(),
                cited: *n,
                skill_sum: *sk,
            })
            .collect();
        basis.sort_by(|a, b| b.skill_sum.total_cmp(&a.skill_sum));
        LedgerReport {
            capacity: self.capacity,
            open: self.open.len(),
            refused_at_capacity: self.refused_at_capacity,
            predictors,
            basis,
        }
    }
}

/// Surprise, in bits, at or above which a `Skilled` predictor's miss recommends a recovery
/// hold: `-log2(0.05)`, i.e. the predictor gave what happened at most a 5 % chance. A proven
/// predictor that wrong means the world is not what the host thinks it is.
pub const SURPRISE_HOLD_BITS: f64 = 4.321_928_094_887_363;

/// A Calibrate trial's committed expectations: the key's expected effects, written down
/// before the press (the 5W1H+BDA "Before").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialExpectation {
    /// The trial these expectations belong to.
    pub trial_id: String,
    /// Ledger ids of the committed predictions, in request order.
    pub prediction_ids: Vec<u64>,
}

/// What a trial's expectations say about the press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpectationVerdict {
    /// Every expected effect happened.
    Met,
    /// At least one expected effect did not happen.
    Missed,
    /// Some expectations have not reached their deadline yet.
    Pending,
    /// The key declares no effects: the expectations cannot judge it.
    NoExpectation,
}

impl ExpectationVerdict {
    /// Combines the verdict with the visual grader's: `Some(pass)` to count the trial,
    /// `None` when it cannot be counted yet. A `Missed` expectation fails a trial the
    /// visual grader passed, since the screen moved but not in the way the key promises.
    #[must_use]
    pub fn counts_as_pass(self, visual_passed: bool) -> Option<bool> {
        match self {
            Self::Met | Self::NoExpectation => Some(visual_passed),
            Self::Missed => Some(false),
            Self::Pending => None,
        }
    }
}

/// One expected effect and what happened (the 5W1H+BDA "After").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpectedEffect {
    /// The tag.
    pub tag: String,
    /// The expected event.
    pub event: TagEvent,
    /// Its committed probability.
    pub probability: f64,
    /// Whether it held; `None` until resolved.
    pub outcome: Option<bool>,
}

/// A trial's expectations graded against resolved predictions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialExpectationGrade {
    /// The trial.
    pub trial_id: String,
    /// The verdict.
    pub verdict: ExpectationVerdict,
    /// Each expectation, in commit order. Unresolved ones still pending in the ledger are
    /// listed from the ledger's open set.
    pub expected: Vec<ExpectedEffect>,
}

/// A proven predictor's large miss, reported by [`PredictionLedger::tick`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Surprise {
    /// The prediction that missed.
    pub prediction_id: u64,
    /// Its predictor.
    pub predictor: String,
    /// The tag.
    pub tag: String,
    /// `-log2` of the probability the predictor gave what happened.
    pub bits: f64,
}

/// One host tick of the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerTick {
    /// Predictions resolved this tick.
    pub resolved: Vec<ResolvedPrediction>,
    /// Capacity after this tick's adjustment.
    pub capacity: usize,
    /// The largest miss by a `Skilled` predictor at or above [`SURPRISE_HOLD_BITS`], if any.
    pub surprise: Option<Surprise>,
}

impl LedgerTick {
    /// Whether a proven predictor was badly surprised: the host should hold irreversible
    /// cards and re-observe. A recommendation only; the host's supervisor decides.
    #[must_use]
    pub fn hold_recommended(&self) -> bool {
        self.surprise.is_some()
    }
}

impl PredictionLedger {
    /// Commits a trial's expectations all together, or none: if they do not all fit or one
    /// is invalid, nothing stays open and the error is returned.
    pub fn expect_trial(
        &mut self,
        trial_id: &str,
        requests: Vec<PredictionRequest>,
        now_ms: u64,
        tags: &TagDatabase,
    ) -> Result<TrialExpectation, LedgerError> {
        if self.open.len() + requests.len() > self.capacity {
            self.refused_at_capacity = self.refused_at_capacity.saturating_add(1);
            return Err(LedgerError::AtCapacity);
        }
        let mut ids = Vec::with_capacity(requests.len());
        for req in requests {
            match self.commit(req, now_ms, tags) {
                Ok(id) => ids.push(id),
                Err(e) => {
                    self.open.retain(|p| !ids.contains(&p.id));
                    return Err(e);
                }
            }
        }
        Ok(TrialExpectation {
            trial_id: trial_id.into(),
            prediction_ids: ids,
        })
    }

    /// Grades `expectation` from `resolved` (this and earlier ticks' results the caller kept)
    /// and the ledger's still-open predictions.
    #[must_use]
    pub fn grade_trial(
        &self,
        expectation: &TrialExpectation,
        resolved: &[ResolvedPrediction],
    ) -> TrialExpectationGrade {
        let mut expected = Vec::with_capacity(expectation.prediction_ids.len());
        for id in &expectation.prediction_ids {
            if let Some(r) = resolved.iter().find(|r| r.prediction.id == *id) {
                let req = &r.prediction.request;
                expected.push(ExpectedEffect {
                    tag: req.tag.clone(),
                    event: req.event,
                    probability: req.probability,
                    outcome: Some(r.outcome),
                });
            } else if let Some(p) = self.open.iter().find(|p| p.id == *id) {
                expected.push(ExpectedEffect {
                    tag: p.request.tag.clone(),
                    event: p.request.event,
                    probability: p.request.probability,
                    outcome: None,
                });
            }
            // An id in neither was resolved and dropped by the caller: it cannot be judged,
            // so it is left out and the verdict below counts it as pending.
        }
        let verdict = if expectation.prediction_ids.is_empty() {
            ExpectationVerdict::NoExpectation
        } else if expected.iter().any(|e| e.outcome == Some(false)) {
            ExpectationVerdict::Missed
        } else if expected.len() < expectation.prediction_ids.len()
            || expected.iter().any(|e| e.outcome.is_none())
        {
            ExpectationVerdict::Pending
        } else {
            ExpectationVerdict::Met
        };
        TrialExpectationGrade {
            trial_id: expectation.trial_id.clone(),
            verdict,
            expected,
        }
    }

    /// One host tick: resolves due predictions, adjusts capacity from `headroom` (spare
    /// scan-time fraction) and reports the largest surprise from a `Skilled` predictor.
    pub fn tick(&mut self, now_ms: u64, tags: &TagDatabase, headroom: f64) -> LedgerTick {
        let resolved = self.resolve(now_ms, tags);
        let capacity = self.adapt_capacity(headroom);
        let surprise = resolved
            .iter()
            .filter(|r| self.status(&r.prediction.request.predictor) == SkillStatus::Skilled)
            .map(|r| {
                let p = r.prediction.request.probability;
                let given = if r.outcome { p } else { 1.0 - p };
                // A zero probability on what happened is infinite surprise; clamp to keep
                // the value finite and serializable.
                (r, -given.max(1e-12).log2())
            })
            .filter(|(_, bits)| *bits >= SURPRISE_HOLD_BITS)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(r, bits)| Surprise {
                prediction_id: r.prediction.id,
                predictor: r.prediction.request.predictor.clone(),
                tag: r.prediction.request.tag.clone(),
                bits,
            });
        LedgerTick {
            resolved,
            capacity,
            surprise,
        }
    }
}
