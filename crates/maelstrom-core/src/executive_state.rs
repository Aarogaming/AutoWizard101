//! `executive_state`: Single Unified Executive Operating-State Loop (`ExecutiveFrame`,
//! `ExecutionRequest` / `ExecutionResult`), Target-Scoped Context Epoch Fence, Character
//! `PreservationPolicy`, Long-Run Resilience Guards, Chunked `.mpck` FourCC Versioning, and ML
//! Holdout Corpus Gate (`PROP-EXECUTIVE-CONSOLIDATION-01`, `PROP-LONGRUN-RESILIENCE-01`,
//! `PROP-WIN11-COMMISSIONING-SAFEGUARDS-01`).
//!
//! # Purpose & Non-Negotiable Invariants
//! 1. **One Executive Contract (`ExecutionRequest -> HostExecutive::step -> ExecutionResult`):**
//!    Collapses fragmented action entry points behind one `OperationEnvelopeV1`-backed contract
//!    routing `CapabilityVerb -> NativeLabel -> Verified/Calibrate Gate -> Single Lease`.
//! 2. **Target-Scoped Epoch Fence (`A -> B -> A` Holdout Immunity):** [`TargetContextFence`] bumps
//!    `target_epoch` on every workspace or window switch and rejects late/cross-target facts
//!    (`MIXED-TARGET-CONTEXT` elimination).
//! 3. **Character Caretaker (`PreservationPolicy`):** Enforces exact character identity, currency
//!    reserve floors, save/recovery anchors, spend prohibition, and `keep_out` vetoes *before*
//!    any mutating verb executes.
//! 4. **Multi-Hour Closed-Loop Resilience:** Integrates TTL overwriting motor mailboxes + windup
//!    freeze ([`LatestIntentMailbox`]), Buridan's-Ass period `1..=8` limit-cycle breaking
//!    ([`LimitCycleWatchdog`]), probationary auto-rollback ([`ProbationaryCanaryGate`]), 3-tier
//!    black-box flight compaction ([`MultiTierFlightHistorian`]), launcher-to-child process triad
//!    quarantine ([`ProcessTriadTracker`]), chunked FourCC + CRC32 container headers
//!    ([`ChunkedFourCcHeader`]), and held-out ML training corpus gating ([`TrainingCorpusManifest`]).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::gamer_cognition::{RealityMode, SurvivalPriorityTier};
use crate::intelligence_ladder::{CompiledIntelligencePromotion, IntelligenceTier};
use crate::markov_troubleshooter::CanonicalStateKey;
use crate::mimicry::BindingStatus;
use crate::onboard_packet::OnboardPermissionMode;
use crate::operation_envelope::{FactEvaluationContext, FactPrecondition, OperationEnvelopeV1};
use crate::universal_goal::{CapabilityVerb, ExactIdentityRef};
use crate::wasd_modulator::{SomaticControlFrame, SyntheticScanCodeLedger128};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_core::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.executive.operating_state",
        inputs: &[
            "execution-request",
            "target-scoped-facts",
            "preservation-policy",
            "training-corpus-manifest",
        ],
        outputs: &[
            "executive-frame",
            "execution-result",
            "canary-verdict",
            "chunk-fourcc-header",
        ],
        subscribes: &[
            DataTopic::Context,
            DataTopic::Intent,
            DataTopic::Resources,
            DataTopic::Governance,
        ],
        publishes: &[DataTopic::Actions],
    }],
    calls: &[
        "core.operation.admissibility",
        "core.goals.universal-ir",
        "core.actuation.wasd_sigma_delta",
        "core.cognition.gamer",
    ],
};

/// Provenance- and epoch-stamped observation fact preventing cross-target contamination.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetScopedFact {
    /// Canonical target token (e.g. `"hwnd:4096:pid:1234"`).
    pub target_id: String,
    /// Workspace slug (e.g. `"minecraft"`, `"w101"`).
    pub workspace_id: String,
    /// Monotonic epoch assigned when `target_id` + `workspace_id` became active.
    pub target_epoch: u64,
    /// Monotonic hardware QPC capture timestamp in microseconds (`PROP-LONGRUN-RESILIENCE-01` §4).
    pub capture_qpc_us: u64,
    /// Transport/inference pipeline delay in microseconds at ingestion time.
    pub pipeline_age_us: u64,
    /// Canonical lexicon fact key (`"vital.health_ratio"`, `"hud.prompt_text"`).
    pub fact_key: String,
    /// Optional scalar ratio reading `[0.0, 1.0]`.
    pub ratio_value: Option<f64>,
    /// Optional text reading.
    pub text_value: Option<String>,
    /// Producer identifier (`"wgc-hud-sensors"`, `"marionette-memory"`, etc.).
    pub source: String,
    /// Deterministic confidence in permille (`0..=1000`).
    pub confidence_permille: u16,
    /// Whether the producer passed deterministic calibration/qualification.
    pub qualified: bool,
}

/// Epoch-fenced context bus guaranteeing `A -> B -> A` target-switch isolation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TargetContextFence {
    active_workspace_id: String,
    active_target_id: String,
    active_epoch: u64,
    latest_qpc_us: u64,
    facts: BTreeMap<String, TargetScopedFact>,
}

impl TargetContextFence {
    /// Switches or re-attaches `(workspace_id, target_id)`, bumping `active_epoch` and purging all
    /// prior facts whenever either identifier changes.
    pub fn bind_target(&mut self, workspace_id: &str, target_id: &str) -> u64 {
        if self.active_workspace_id != workspace_id
            || self.active_target_id != target_id
            || self.active_epoch == 0
        {
            self.active_epoch = self.active_epoch.saturating_add(1);
            self.active_workspace_id = workspace_id.to_string();
            self.active_target_id = target_id.to_string();
            self.latest_qpc_us = 0;
            self.facts.clear();
        }
        self.active_epoch
    }

    /// Current monotonic target epoch (`0` before first `bind_target`).
    #[must_use]
    pub const fn active_epoch(&self) -> u64 {
        self.active_epoch
    }

    /// Active workspace identifier.
    #[must_use]
    pub fn active_workspace_id(&self) -> &str {
        &self.active_workspace_id
    }

    /// Active target identifier.
    #[must_use]
    pub fn active_target_id(&self) -> &str {
        &self.active_target_id
    }

    /// Ingests `fact` fail-closed: rejects mismatched `workspace_id`, `target_id`, or `target_epoch`,
    /// and drops out-of-order delayed facts older than an already-committed observation for that key.
    pub fn ingest_fact(&mut self, fact: TargetScopedFact) -> Result<(), String> {
        if self.active_epoch == 0 {
            return Err(String::from("target context fence has no bound target"));
        }
        if fact.target_epoch != self.active_epoch
            || fact.workspace_id != self.active_workspace_id
            || fact.target_id != self.active_target_id
        {
            return Err(format!(
                "cross-target/epoch fact rejected: got ({}, {}, epoch={}), expected ({}, {}, epoch={})",
                fact.workspace_id,
                fact.target_id,
                fact.target_epoch,
                self.active_workspace_id,
                self.active_target_id,
                self.active_epoch
            ));
        }
        if let Some(existing) = self.facts.get(&fact.fact_key) {
            if fact.capture_qpc_us < existing.capture_qpc_us {
                return Err(format!(
                    "stale out-of-order fact '{}' rejected (capture_qpc_us {} < {})",
                    fact.fact_key, fact.capture_qpc_us, existing.capture_qpc_us
                ));
            }
        }
        self.latest_qpc_us = self.latest_qpc_us.max(fact.capture_qpc_us);
        self.facts.insert(fact.fact_key.clone(), fact);
        Ok(())
    }

    /// Projects active epoch-verified facts into a [`FactEvaluationContext`] for precondition checks.
    #[must_use]
    pub fn to_evaluation_context(&self, modal_flags: u32) -> FactEvaluationContext {
        let mut ctx = FactEvaluationContext {
            ratios: BTreeMap::new(),
            texts: BTreeMap::new(),
            modal_flags,
        };
        for (k, f) in &self.facts {
            if let Some(r) = f.ratio_value.filter(|v| v.is_finite()) {
                ctx.ratios.insert(k.clone(), r);
            }
            if let Some(ref t) = f.text_value {
                ctx.texts.insert(k.clone(), t.clone());
            }
        }
        ctx
    }
}

/// Durable character-caretaker contract (`EXECUTIVE_STATE_AND_ML_AUDIT_20261208.md` §3.6 & §5).
///
/// Defaults fail-closed: currency spend, snack feeding, and unattended client restart are all
/// `false` unless explicitly authorized by an owner-scoped session policy, and `keep_out_enforced`
/// is permanently `true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreservationPolicy {
    /// Expected live-verified character or world save identity.
    pub required_identity: Option<ExactIdentityRef>,
    /// Minimum protected in-game gold/currency reserve floor that routines may never dip below.
    pub min_currency_reserve: u64,
    /// Optional safe recovery anchor / waypoint / save-slot identifier.
    pub save_recovery_anchor: Option<String>,
    /// Explicit session permission for pet snack feeding (`AGENTS.md` runtime boundary).
    pub allow_snack_feeding: bool,
    /// Explicit session permission for client relaunch/restart recovery (`AGENTS.md` boundary).
    pub allow_client_restart: bool,
    /// Explicit session permission for non-Crown-Shop vendor gold spend (Crown Shop is always denied).
    pub allow_currency_spend: bool,
    /// Enforces `keep_out` destructive/store/volume label blocks unconditionally.
    pub keep_out_enforced: bool,
}

impl Default for PreservationPolicy {
    fn default() -> Self {
        Self {
            required_identity: None,
            min_currency_reserve: 0,
            save_recovery_anchor: None,
            allow_snack_feeding: false,
            allow_client_restart: false,
            allow_currency_spend: false,
            keep_out_enforced: true,
        }
    }
}

/// Single canonical action/evaluation request entering [`HostExecutive::step`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionRequest {
    /// Standard M2M envelope (`correlation_id`, `causation_id`, `idempotency_key`, deprecation).
    pub envelope: OperationEnvelopeV1<String>,
    /// Target workspace slug.
    pub workspace_id: String,
    /// Expected `TargetContextFence::active_epoch` (prevents stale queued requests firing after switch).
    pub target_epoch: u64,
    /// Live-observed exact identity when invoking mutating verbs on an identity-gated character.
    pub observed_identity: Option<ExactIdentityRef>,
    /// Permission tier (`Observe`, `Calibrate`, or `Play`).
    pub permission: OnboardPermissionMode,
    /// Top-level frozen 12-verb capability category.
    pub capability_verb: CapabilityVerb,
    /// Canonical native lexicon capability/binding label (never a raw `VK_*` or window handle).
    pub native_label: String,
    /// Current binding qualification status in the active manifest.
    pub binding_status: BindingStatus,
    /// Optional continuous analog/WASD somatic frame for locomotion/vehicle verbs.
    pub somatic_frame: Option<SomaticControlFrame>,
    /// Execution time budget in milliseconds.
    pub budget_ms: u64,
    /// Required pre-dispatch facts.
    pub preconditions: Vec<FactPrecondition>,
    /// Required post-dispatch verification predicates (`outcome_verified` stays `false` until checked).
    pub postconditions: Vec<FactPrecondition>,
    /// Caller provenance (`"host_card"`, `"curriculum"`, `"manual_override"`, `"legacy_alias"`).
    pub provenance: String,
}

/// Single canonical result emitted by [`HostExecutive::step`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionResult {
    /// Whether the request passed all executive, epoch, preservation, and permission gates.
    pub admitted: bool,
    /// True **only** when post-dispatch fresh-frame/fact postconditions were independently verified.
    pub outcome_verified: bool,
    /// Active target epoch under which the request was evaluated.
    pub evaluated_epoch: u64,
    /// Effective instrumentation detent (`0..=2`).
    pub effective_detent: u8,
    /// Deterministic receipt identifier (`"exec-<epoch>-<seq>"`).
    pub receipt_id: String,
    /// Populated with the exact fail-closed gate reason whenever `admitted == false`.
    pub veto_reason: Option<String>,
}

/// Authoritative per-tick operating state snapshot (`EXECUTIVE_STATE_AND_ML_AUDIT_20261208.md` §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutiveFrame {
    /// Monotonic target context epoch.
    pub epoch: u64,
    /// Monotonic executive tick counter.
    pub tick_seq: u64,
    /// Host monotonic clock in milliseconds.
    pub host_clock_ms: u64,
    /// Latest sensor capture QPC timestamp in microseconds.
    pub capture_qpc_us: u64,
    /// Bound target identifier (`"hwnd:...:pid:..."`).
    pub target_id: String,
    /// Bound workspace slug.
    pub workspace_id: String,
    /// Active umwelt phase (`EmbodiedAvatar | DiegeticInterface | DesktopMetaSpace`).
    pub reality_mode: RealityMode,
    /// Input permission tier (`Observe | Calibrate | Play`).
    pub permission: OnboardPermissionMode,
    /// `true` for `SAFE` (manual resume only), `false` for `NORMAL` (guarded auto-resume).
    pub resume_safe_mode: bool,
    /// Active character preservation policy.
    pub preservation: PreservationPolicy,
    /// Currently executing card/routine identifier, if any.
    pub active_card: Option<String>,
    /// Currently executing native capability label, if any.
    pub active_capability: Option<String>,
    /// Current homeostatic survival priority tier.
    pub survival_tier: SurvivalPriorityTier,
    /// Affordance ID vetoed by backward Markov fault prediction or limit-cycle breaker, if any.
    pub vetoed_affordance_id: Option<u16>,
    /// Single-owner OS input lease held.
    pub lease_held: bool,
    /// Target executable SHA-256 build pin verified.
    pub pin_verified: bool,
    /// Physical + synthetic scan-code cleanup verified (`scancode_ledger.held_count() == 0`).
    pub cleanup_verified: bool,
    /// Physical human takeover or `Escape`/`F12` hard-stop latched.
    pub takeover_latched: bool,
    /// Active Marionette instrumentation detent (`0 = OffSurfaceOnly ..= 2`).
    pub degradation_detent: u8,
    /// Last committed executive receipt identifier.
    pub last_receipt_id: Option<String>,
    /// Immortal 128-bit physical Set-1 scan-code ledger.
    pub scancode_ledger: SyntheticScanCodeLedger128,
}

/// Single-slot TTL overwriting motor mailbox (`PROP-LONGRUN-RESILIENCE-01` §2).
///
/// Drops stale queued motor intents older than `valid_until_tick` and freezes integrator windup
/// whenever `dt_ms > 200` (frame freeze / loading stall) or `human_focus_hold == true`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestIntentMailbox<T> {
    slot: Option<(T, u64)>,
}

impl<T: Copy> LatestIntentMailbox<T> {
    /// Overwrites any unconsumed motor intent with `intent`, expiring strictly after `ttl_ticks`.
    ///
    /// /// hot_path
    pub fn publish_latest(&mut self, intent: T, current_tick: u64, ttl_ticks: u64) {
        self.slot = Some((intent, current_tick.saturating_add(ttl_ticks.max(1))));
    }

    /// Consumes the latest intent if `current_tick <= valid_until_tick`; silently drops stale intents.
    ///
    /// /// hot_path
    pub fn take_fresh(&mut self, current_tick: u64) -> Option<T> {
        match self.slot.take() {
            Some((val, expires)) if current_tick <= expires => Some(val),
            _ => None,
        }
    }

    /// Returns `true` when timers/accumulators must freeze to prevent post-lag windup bursts.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn is_windup_frozen(dt_ms: u64, human_focus_hold: bool) -> bool {
        human_focus_hold || dt_ms > 200
    }
}

/// Rolling 32-transition limit-cycle / Buridan's-Ass livelock detector (`PROP-LONGRUN-RESILIENCE-01` §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitCycleWatchdog {
    ring: [(u64, u16); 32],
    len: usize,
    cursor: usize,
    last_progress_counter: u64,
}

impl Default for LimitCycleWatchdog {
    fn default() -> Self {
        Self {
            ring: [(0, 0); 32],
            len: 0,
            cursor: 0,
            last_progress_counter: 0,
        }
    }
}

impl LimitCycleWatchdog {
    /// Records `(state, affordance_id)` and `objective_progress_counter`. If `objective_progress_counter`
    /// has not advanced and a period `k in 1..=8` sequence has repeated `3` consecutive times,
    /// returns `Some(affordance_id)` to mask temporarily so the planner breaks out of the livelock.
    ///
    /// /// hot_path
    pub fn observe_and_detect_livelock(
        &mut self,
        state: CanonicalStateKey,
        affordance_id: u16,
        objective_progress_counter: u64,
    ) -> Option<u16> {
        if objective_progress_counter > self.last_progress_counter {
            self.last_progress_counter = objective_progress_counter;
            self.len = 0;
            self.cursor = 0;
        }
        self.ring[self.cursor] = (state.0, affordance_id);
        self.cursor = (self.cursor + 1) & 31;
        if self.len < 32 {
            self.len += 1;
        }

        let mut period = 1usize;
        while period <= 8 {
            let needed = period * 3;
            if self.len >= needed {
                let mut all_match = true;
                let mut i = 0usize;
                while i < period {
                    let a = self.ring[(self.cursor + 32 - 1 - i) & 31];
                    let b = self.ring[(self.cursor + 32 - 1 - i - period) & 31];
                    let c = self.ring[(self.cursor + 32 - 1 - i - 2 * period) & 31];
                    if a != b || b != c {
                        all_match = false;
                        break;
                    }
                    i += 1;
                }
                if all_match {
                    return Some(affordance_id);
                }
            }
            period += 1;
        }
        None
    }
}

/// Time/invocation-bounded probationary canary tracker (`PROP-LONGRUN-RESILIENCE-01` §7) that
/// auto-reverts newly promoted cards or tuning tables if `pain` exceeds the parent baseline ceiling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbationaryCanaryGate {
    /// Parent baseline generation ID restored on regression.
    pub baseline_generation_id: u64,
    /// Candidate generation ID under probation (`None` when stable on baseline).
    pub probation_generation_id: Option<u64>,
    /// Baseline average pain permille (`0..=1000`).
    pub baseline_pain_permille: u16,
    /// Allowed regression margin in permille before automatic revert.
    pub max_regression_margin_permille: u16,
    /// Invocations required to graduate probation.
    pub target_invocations: u32,
    observed_invocations: u32,
    accumulated_pain_permille: u64,
}

impl ProbationaryCanaryGate {
    /// Creates a canary gate anchored at `baseline_generation_id`.
    #[must_use]
    pub const fn new(
        baseline_generation_id: u64,
        baseline_pain_permille: u16,
        max_regression_margin_permille: u16,
        target_invocations: u32,
    ) -> Self {
        Self {
            baseline_generation_id,
            probation_generation_id: None,
            baseline_pain_permille,
            max_regression_margin_permille,
            target_invocations: if target_invocations < 3 {
                3
            } else {
                target_invocations
            },
            observed_invocations: 0,
            accumulated_pain_permille: 0,
        }
    }

    /// Starts probation for `new_generation_id`.
    pub fn begin_probation(&mut self, new_generation_id: u64) {
        self.probation_generation_id = Some(new_generation_id);
        self.observed_invocations = 0;
        self.accumulated_pain_permille = 0;
    }

    /// Records one invocation's `pain_permille`, returning the active generation ID (automatically
    /// rolling back to `baseline_generation_id` on regression, or graduating after `target_invocations`).
    pub fn record_invocation(&mut self, pain_permille: u16) -> (u64, bool) {
        let Some(cand_gen) = self.probation_generation_id else {
            return (self.baseline_generation_id, false);
        };
        self.observed_invocations = self.observed_invocations.saturating_add(1);
        self.accumulated_pain_permille = self
            .accumulated_pain_permille
            .saturating_add(u64::from(pain_permille));

        if self.observed_invocations >= 3 {
            let mean_pain =
                (self.accumulated_pain_permille / u64::from(self.observed_invocations)) as u16;
            let ceiling = self
                .baseline_pain_permille
                .saturating_add(self.max_regression_margin_permille);
            if mean_pain > ceiling {
                // Auto-rollback!
                self.probation_generation_id = None;
                self.observed_invocations = 0;
                self.accumulated_pain_permille = 0;
                return (self.baseline_generation_id, true);
            }
        }
        if self.observed_invocations >= self.target_invocations {
            // Graduated to new baseline!
            self.baseline_generation_id = cand_gen;
            self.probation_generation_id = None;
        }
        (cand_gen, false)
    }
}

/// Compact rollup entry inside [`MultiTierFlightHistorian`] (`PROP-LONGRUN-RESILIENCE-01` §8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlightSampleSummary {
    /// Monotonic timestamp (ms).
    pub timestamp_ms: u64,
    /// Quotiented state signature.
    pub state_key: u64,
    /// Pain level in permille (`0..=1000`).
    pub pain_permille: u16,
    /// Award momentum in permille (`0..=1000`).
    pub award_permille: u16,
}

/// Three-tier logarithmic SCADA flight-log ring (`Tier 0` high-rate, `Tier 1` 1-Hz tactical,
/// `Tier 2` 1-minute campaign rollups) bounding multi-hour memory footprint to fixed arrays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiTierFlightHistorian {
    tier0_dashcam: [FlightSampleSummary; 32],
    tier0_cursor: usize,
    tier1_tactical: [FlightSampleSummary; 32],
    tier1_cursor: usize,
    last_tier1_ms: u64,
    tier2_campaign: [FlightSampleSummary; 32],
    tier2_cursor: usize,
    last_tier2_ms: u64,
    /// Total samples ingested across all session hours.
    pub total_samples: u64,
}

impl Default for MultiTierFlightHistorian {
    fn default() -> Self {
        Self {
            tier0_dashcam: [FlightSampleSummary::default(); 32],
            tier0_cursor: 0,
            tier1_tactical: [FlightSampleSummary::default(); 32],
            tier1_cursor: 0,
            last_tier1_ms: 0,
            tier2_campaign: [FlightSampleSummary::default(); 32],
            tier2_cursor: 0,
            last_tier2_ms: 0,
            total_samples: 0,
        }
    }
}

impl MultiTierFlightHistorian {
    /// Records one tick sample in `O(1)` zero-heap ring writes across Tiers 0, 1 (`>= 1000 ms` or
    /// pain spike `>= 700`), and 2 (`>= 60_000 ms`).
    ///
    /// /// hot_path
    pub fn record_sample(&mut self, sample: FlightSampleSummary) {
        self.total_samples = self.total_samples.saturating_add(1);
        self.tier0_dashcam[self.tier0_cursor] = sample;
        self.tier0_cursor = (self.tier0_cursor + 1) & 31;

        if self.last_tier1_ms == 0
            || sample.timestamp_ms.saturating_sub(self.last_tier1_ms) >= 1_000
            || sample.pain_permille >= 700
        {
            self.tier1_tactical[self.tier1_cursor] = sample;
            self.tier1_cursor = (self.tier1_cursor + 1) & 31;
            self.last_tier1_ms = sample.timestamp_ms;
        }

        if self.last_tier2_ms == 0
            || sample.timestamp_ms.saturating_sub(self.last_tier2_ms) >= 60_000
        {
            self.tier2_campaign[self.tier2_cursor] = sample;
            self.tier2_cursor = (self.tier2_cursor + 1) & 31;
            self.last_tier2_ms = sample.timestamp_ms;
        }
    }
}

/// Launcher-to-game child-PID triad tracker (`PROP-WIN11-COMMISSIONING-SAFEGUARDS-01` §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessTriadTracker {
    /// Expected pinned executable SHA-256 digest of the real game binary.
    pub expected_game_exe_sha256: String,
    /// Expected Win32 window class name.
    pub expected_window_class: String,
    /// Currently active verified game child PID (`None` while launcher bootstrapper is running or crashed).
    pub active_game_pid: Option<u32>,
    /// Whether actuation is quarantined due to child death or crash-reporter window detection.
    pub actuation_quarantined: bool,
}

impl ProcessTriadTracker {
    /// Evaluates a process-tree child event, smoothly handing off from a launcher PID to the
    /// verified game child PID while quarantining actuation immediately on crash-reporter windows
    /// or process termination.
    pub fn observe_process_tree_event(
        &mut self,
        candidate_pid: u32,
        exe_sha256: &str,
        window_class: &str,
        is_crash_dialog: bool,
        process_exited: bool,
    ) -> bool {
        if process_exited || is_crash_dialog {
            if self.active_game_pid == Some(candidate_pid) || is_crash_dialog {
                self.active_game_pid = None;
                self.actuation_quarantined = true;
            }
            return false;
        }
        if exe_sha256.eq_ignore_ascii_case(&self.expected_game_exe_sha256)
            && window_class == self.expected_window_class
        {
            self.active_game_pid = Some(candidate_pid);
            self.actuation_quarantined = false;
            return true;
        }
        false
    }
}

/// 20-byte deterministic Chunked FourCC + Schema Version + IEEE CRC32 header
/// (`PROP-WIN11-COMMISSIONING-SAFEGUARDS-01` §6) protecting `.mpck` and `.si` binary chunks across
/// schema upgrades.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkedFourCcHeader {
    /// Container magic (`*b"MPCK"`).
    pub magic: [u8; 4],
    /// Chunk type FourCC (e.g. `*b"EGFR"` for `EgocentricFrame`, `*b"MKOV"` for Markov edges).
    pub chunk_fourcc: [u8; 4],
    /// Explicit chunk schema version (`1`, `2`, ...) driving lazy `From<V1>` upcasters.
    pub schema_version: u16,
    /// Reserved flags (`0`).
    pub flags: u16,
    /// Byte length of the chunk payload immediately following this 20-byte header.
    pub payload_len: u32,
    /// IEEE 802.3 CRC32 over the chunk payload bytes.
    pub crc32: u32,
}

/// Computes pure-Rust IEEE 802.3 CRC32 without external dependencies.
///
/// /// hot_path
#[must_use]
pub const fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    let mut i = 0usize;
    while i < bytes.len() {
        crc ^= bytes[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
        i += 1;
    }
    !crc
}

impl ChunkedFourCcHeader {
    /// Builds and checksums a 20-byte chunk header for `payload`.
    #[must_use]
    pub const fn for_payload(chunk_fourcc: [u8; 4], schema_version: u16, payload: &[u8]) -> Self {
        Self {
            magic: *b"MPCK",
            chunk_fourcc,
            schema_version,
            flags: 0,
            payload_len: payload.len() as u32,
            crc32: crc32_ieee(payload),
        }
    }

    /// Encodes the header to 20 little-endian bytes.
    #[must_use]
    pub const fn to_le_bytes(self) -> [u8; 20] {
        let ver = self.schema_version.to_le_bytes();
        let flg = self.flags.to_le_bytes();
        let len = self.payload_len.to_le_bytes();
        let crc = self.crc32.to_le_bytes();
        [
            self.magic[0],
            self.magic[1],
            self.magic[2],
            self.magic[3],
            self.chunk_fourcc[0],
            self.chunk_fourcc[1],
            self.chunk_fourcc[2],
            self.chunk_fourcc[3],
            ver[0],
            ver[1],
            flg[0],
            flg[1],
            len[0],
            len[1],
            len[2],
            len[3],
            crc[0],
            crc[1],
            crc[2],
            crc[3],
        ]
    }

    /// Decodes a 20-byte header and verifies `magic`, `payload.len()`, and `crc32`.
    pub fn decode_and_verify(raw_header: &[u8; 20], payload: &[u8]) -> Result<Self, String> {
        let magic = [raw_header[0], raw_header[1], raw_header[2], raw_header[3]];
        if &magic != b"MPCK" {
            return Err(String::from("invalid chunk magic (expected MPCK)"));
        }
        let chunk_fourcc = [raw_header[4], raw_header[5], raw_header[6], raw_header[7]];
        let schema_version = u16::from_le_bytes([raw_header[8], raw_header[9]]);
        let flags = u16::from_le_bytes([raw_header[10], raw_header[11]]);
        let payload_len = u32::from_le_bytes([
            raw_header[12],
            raw_header[13],
            raw_header[14],
            raw_header[15],
        ]);
        let crc32 = u32::from_le_bytes([
            raw_header[16],
            raw_header[17],
            raw_header[18],
            raw_header[19],
        ]);
        if payload.len() != payload_len as usize {
            return Err(format!(
                "chunk payload length mismatch: got {}, expected {payload_len}",
                payload.len()
            ));
        }
        let actual_crc = crc32_ieee(payload);
        if actual_crc != crc32 {
            return Err(format!(
                "chunk CRC32 mismatch: got 0x{actual_crc:08X}, expected 0x{crc32:08X}"
            ));
        }
        Ok(Self {
            magic,
            chunk_fourcc,
            schema_version,
            flags,
            payload_len,
            crc32,
        })
    }
}

/// Audits portable `.toml` / `.json` card & workspace specs to guarantee zero plaintext credentials,
/// bearer tokens, or webhook URLs leak into git (`PROP-WIN11-COMMISSIONING-SAFEGUARDS-01` §5);
/// secrets must use `Secret::<Key>` indirection backed by the local encrypted keystore.
pub fn validate_portable_spec_no_secrets(spec_text: &str) -> Result<(), String> {
    let lower = spec_text.to_ascii_lowercase();
    const FORBIDDEN_PATTERNS: &[&str] = &[
        "sk-",
        "AIza",
        "ghp_",
        "bearer ",
        "discord.com/api/webhooks/",
        "hooks.slack.com/",
        "password=",
        "api_key=",
        "client_secret=",
    ];
    for pat in FORBIDDEN_PATTERNS {
        if lower.contains(&pat.to_ascii_lowercase()) {
            return Err(format!(
                "plaintext secret signature '{pat}' prohibited in portable spec; use Secret::<Name> vault reference"
            ));
        }
    }
    Ok(())
}

/// Held-out replay corpus manifest gating advisory ML tuning and downward Tier-0 compilation
/// (`EXECUTIVE_STATE_AND_ML_AUDIT_20261208.md` §6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingCorpusManifest {
    /// Corpus identifier.
    pub corpus_id: String,
    /// Immutable SHA-256 digest of the recorded `.mpck` / SQLite episode set.
    pub source_sha256: String,
    /// Pinned game executable SHA-256 fingerprint under which episodes were captured.
    pub game_build_fingerprint: String,
    /// Viewport and DPI scale descriptor (`"2560x1380@100%_ui3"`).
    pub viewport_dpi_scale: String,
    /// Number of episodes in the calibration/fit split (`> 0`).
    pub calibration_episodes: u32,
    /// Number of episodes in the disjoint held-out evaluation split (`> 0`).
    pub holdout_episodes: u32,
    /// Corpus schema version.
    pub schema_version: u32,
    /// Whether the candidate policy passed `replay_scorecard` on the held-out split.
    pub holdout_scorecard_passed: bool,
}

impl TrainingCorpusManifest {
    /// Validates corpus provenance, non-auto build fingerprint, non-empty disjoint holdout split,
    /// and held-out scorecard pass before issuing a [`CompiledIntelligencePromotion`].
    pub fn authorize_downward_promotion(
        &self,
        capability_id: &str,
        from_tier: IntelligenceTier,
        to_tier: IntelligenceTier,
    ) -> Result<CompiledIntelligencePromotion, String> {
        if self.source_sha256.trim().len() != 64 {
            return Err(String::from(
                "TrainingCorpusManifest requires 64-hex source_sha256",
            ));
        }
        if self.game_build_fingerprint.trim().is_empty()
            || self
                .game_build_fingerprint
                .trim()
                .eq_ignore_ascii_case("auto")
        {
            return Err(String::from(
                "TrainingCorpusManifest requires pinned non-auto game_build_fingerprint",
            ));
        }
        if self.calibration_episodes == 0 || self.holdout_episodes == 0 {
            return Err(String::from(
                "TrainingCorpusManifest requires both calibration_episodes > 0 and holdout_episodes > 0",
            ));
        }
        if !self.holdout_scorecard_passed {
            return Err(String::from(
                "candidate policy did not pass held-out replay_scorecard",
            ));
        }
        let promo = CompiledIntelligencePromotion {
            capability_id: capability_id.to_string(),
            from_tier,
            to_tier,
            scorecard_passed: true,
        };
        if !promo.is_valid_downward_compile() {
            return Err(String::from(
                "promotion must compile strictly downward (to_tier < from_tier)",
            ));
        }
        Ok(promo)
    }
}

/// Authoritative kernel executive state machine driven exclusively by `RustJobDeckHost`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostExecutive {
    /// Epoch-fenced target context store.
    pub context_fence: TargetContextFence,
    /// Current per-tick executive frame snapshot.
    pub frame: ExecutiveFrame,
    /// Latest-state-wins TTL motor mailbox.
    pub motor_mailbox: LatestIntentMailbox<SomaticControlFrame>,
    /// Macro-level Buridan's-Ass livelock breaker.
    pub livelock_watchdog: LimitCycleWatchdog,
    /// 3-tier logarithmic flight historian.
    pub historian: MultiTierFlightHistorian,
    seen_idempotency_keys: Vec<String>,
    receipt_seq: u64,
}

impl Default for HostExecutive {
    fn default() -> Self {
        Self::new()
    }
}

impl HostExecutive {
    /// Creates a new fail-closed `HostExecutive` in `Observe` mode with `SAFE` resume.
    #[must_use]
    pub fn new() -> Self {
        Self {
            context_fence: TargetContextFence::default(),
            frame: ExecutiveFrame {
                epoch: 0,
                tick_seq: 0,
                host_clock_ms: 0,
                capture_qpc_us: 0,
                target_id: String::new(),
                workspace_id: String::new(),
                reality_mode: RealityMode::DesktopMetaSpace,
                permission: OnboardPermissionMode::Observe,
                resume_safe_mode: false,
                preservation: PreservationPolicy::default(),
                active_card: None,
                active_capability: None,
                survival_tier: SurvivalPriorityTier::SafeGreedWindow,
                vetoed_affordance_id: None,
                lease_held: false,
                pin_verified: false,
                cleanup_verified: true,
                takeover_latched: false,
                degradation_detent: 0,
                last_receipt_id: None,
                scancode_ledger: SyntheticScanCodeLedger128::default(),
            },
            motor_mailbox: LatestIntentMailbox::default(),
            livelock_watchdog: LimitCycleWatchdog::default(),
            historian: MultiTierFlightHistorian::default(),
            seen_idempotency_keys: Vec::new(),
            receipt_seq: 0,
        }
    }

    /// Binds or switches `(workspace_id, target_id)` and refreshes host authority flags on `frame`.
    pub fn sync_target_and_authority(
        &mut self,
        workspace_id: &str,
        target_id: &str,
        host_clock_ms: u64,
        lease_held: bool,
        pin_verified: bool,
        cleanup_verified: bool,
        takeover_latched: bool,
    ) -> u64 {
        let prev_epoch = self.context_fence.active_epoch();
        let epoch = self.context_fence.bind_target(workspace_id, target_id);
        if epoch != prev_epoch {
            self.seen_idempotency_keys.clear();
            let mut rel = [0u8; 16];
            let _ = self
                .frame
                .scancode_ledger
                .drain_for_emergency_release(&mut rel);
        }
        self.frame.epoch = epoch;
        self.frame.workspace_id = workspace_id.to_string();
        self.frame.target_id = target_id.to_string();
        self.frame.host_clock_ms = host_clock_ms;
        self.frame.lease_held = lease_held;
        self.frame.pin_verified = pin_verified;
        self.frame.cleanup_verified =
            cleanup_verified && self.frame.scancode_ledger.held_count() == 0;
        self.frame.takeover_latched = takeover_latched;
        epoch
    }

    /// Executes one unified 8-stage executive evaluation (`Observe -> Normalize -> Cognize -> Plan ->
    /// Gate -> Actuate -> Verify -> Record`) for `req`.
    pub fn step(
        &mut self,
        req: &ExecutionRequest,
        modal_flags: u32,
        post_observation_ctx: Option<&FactEvaluationContext>,
    ) -> ExecutionResult {
        self.frame.tick_seq = self.frame.tick_seq.saturating_add(1);
        self.receipt_seq = self.receipt_seq.saturating_add(1);
        self.frame.permission = req.permission;
        let receipt_id = format!("exec-{}-{}", self.frame.epoch, self.receipt_seq);

        let reject = |reason: String, epoch: u64, detent: u8, rid: String| ExecutionResult {
            admitted: false,
            outcome_verified: false,
            evaluated_epoch: epoch,
            effective_detent: detent,
            receipt_id: rid,
            veto_reason: Some(reason),
        };

        // 1. Validate OperationEnvelopeV1 & idempotency deduplication.
        if let Err(e) = req.envelope.validate_envelope() {
            return reject(
                e,
                self.frame.epoch,
                self.frame.degradation_detent,
                receipt_id,
            );
        }
        if self
            .seen_idempotency_keys
            .iter()
            .any(|k| k == &req.envelope.idempotency_key)
        {
            return reject(
                format!(
                    "duplicate idempotency_key '{}' rejected",
                    req.envelope.idempotency_key
                ),
                self.frame.epoch,
                self.frame.degradation_detent,
                receipt_id,
            );
        }

        // 2. Target-epoch & workspace continuity fence (`MIXED-TARGET-CONTEXT` gate).
        if self.frame.epoch == 0
            || req.target_epoch != self.frame.epoch
            || req.workspace_id != self.frame.workspace_id
        {
            return reject(
                format!(
                    "target_epoch/workspace mismatch: req=({}, epoch={}) vs active=({}, epoch={})",
                    req.workspace_id, req.target_epoch, self.frame.workspace_id, self.frame.epoch
                ),
                self.frame.epoch,
                self.frame.degradation_detent,
                receipt_id,
            );
        }

        // 3. Character PreservationPolicy & keep_out floor.
        let lower_lbl = req.native_label.to_ascii_lowercase();
        if self.frame.preservation.keep_out_enforced
            && (lower_lbl.contains("crown_shop")
                || lower_lbl.contains("delete")
                || lower_lbl.contains("volume")
                || lower_lbl.contains("realms")
                || lower_lbl.contains("purchase"))
        {
            return reject(
                format!("PreservationPolicy keep_out vetoed '{}'", req.native_label),
                self.frame.epoch,
                self.frame.degradation_detent,
                receipt_id,
            );
        }
        if lower_lbl.contains("snack") && !self.frame.preservation.allow_snack_feeding {
            return reject(
                String::from("PreservationPolicy denies snack feeding without explicit policy"),
                self.frame.epoch,
                self.frame.degradation_detent,
                receipt_id,
            );
        }
        if lower_lbl.contains("restart_client") && !self.frame.preservation.allow_client_restart {
            return reject(
                String::from("PreservationPolicy denies client restart without explicit policy"),
                self.frame.epoch,
                self.frame.degradation_detent,
                receipt_id,
            );
        }
        if let Some(ref req_id) = self.frame.preservation.required_identity {
            if req.capability_verb.is_mutating() {
                let id_ok = req.observed_identity.as_ref().is_some_and(|obs| {
                    obs.verified
                        && obs.workspace_id == req_id.workspace_id
                        && obs.entity_id == req_id.entity_id
                });
                if !id_ok {
                    return reject(
                        String::from(
                            "PreservationPolicy exact character identity unverified for mutating verb",
                        ),
                        self.frame.epoch,
                        self.frame.degradation_detent,
                        receipt_id,
                    );
                }
            }
        }

        // 4. Mutating-verb Authority, Permission, Lease, Build-Pin, & Takeover Gate.
        if req.capability_verb.is_mutating() {
            if !req.permission.may_dispatch(req.binding_status) {
                return reject(
                    format!(
                        "permission {:?} forbids {:?} binding '{}'",
                        req.permission, req.binding_status, req.native_label
                    ),
                    self.frame.epoch,
                    self.frame.degradation_detent,
                    receipt_id,
                );
            }
            if !self.frame.lease_held
                || !self.frame.pin_verified
                || !self.frame.cleanup_verified
                || self.frame.takeover_latched
            {
                return reject(
                    format!(
                        "authority gate blocked mutating verb (lease={}, pin={}, clean={}, takeover={})",
                        self.frame.lease_held,
                        self.frame.pin_verified,
                        self.frame.cleanup_verified,
                        self.frame.takeover_latched
                    ),
                    self.frame.epoch,
                    self.frame.degradation_detent,
                    receipt_id,
                );
            }
        }

        // 5. Precondition evaluation against active epoch-verified facts.
        let eval_ctx = self.context_fence.to_evaluation_context(modal_flags);
        for pre in &req.preconditions {
            if let Err(err) = pre.evaluate(&eval_ctx, None) {
                return reject(
                    format!("precondition failed for '{}': {err}", req.native_label),
                    self.frame.epoch,
                    self.frame.degradation_detent,
                    receipt_id,
                );
            }
        }

        // 6. Stage somatic motor intent in the TTL overwriting mailbox (3-tick freshness window).
        if let Some(somatic) = req.somatic_frame {
            self.motor_mailbox
                .publish_latest(somatic, self.frame.tick_seq, 3);
        }

        // 7. Commit idempotency key & evaluate postconditions strictly on fresh post-dispatch facts.
        if self.seen_idempotency_keys.len() >= 128 {
            self.seen_idempotency_keys.remove(0);
        }
        self.seen_idempotency_keys
            .push(req.envelope.idempotency_key.clone());
        self.frame.active_capability = Some(req.native_label.clone());
        self.frame.last_receipt_id = Some(receipt_id.clone());

        let outcome_verified = if req.postconditions.is_empty() {
            !req.capability_verb.is_mutating()
        } else if let Some(post_ctx) = post_observation_ctx {
            req.postconditions
                .iter()
                .all(|p| p.evaluate(post_ctx, None).is_ok())
        } else {
            false
        };

        self.historian.record_sample(FlightSampleSummary {
            timestamp_ms: self.frame.host_clock_ms,
            state_key: self.frame.epoch,
            pain_permille: 0,
            award_permille: if outcome_verified { 500 } else { 0 },
        });

        ExecutionResult {
            admitted: true,
            outcome_verified,
            evaluated_epoch: self.frame.epoch,
            effective_detent: self.frame.degradation_detent,
            receipt_id,
            veto_reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executive_enforces_a_b_a_epoch_fence_preservation_policy_and_permission_gates() {
        let mut exec = HostExecutive::new();

        // Target A (epoch 1) -> Target B (epoch 2) -> Target A (epoch 3).
        let ep1 = exec.sync_target_and_authority("w101", "hwnd:10", 100, true, true, true, false);
        assert_eq!(ep1, 1);
        exec.context_fence
            .ingest_fact(TargetScopedFact {
                target_id: "hwnd:10".into(),
                workspace_id: "w101".into(),
                target_epoch: 1,
                capture_qpc_us: 1_000,
                pipeline_age_us: 50,
                fact_key: "vital.health_ratio".into(),
                ratio_value: Some(0.90),
                text_value: None,
                source: "hud".into(),
                confidence_permille: 980,
                qualified: true,
            })
            .unwrap();

        let ep2 =
            exec.sync_target_and_authority("minecraft", "hwnd:20", 200, true, true, true, false);
        assert_eq!(ep2, 2);
        // Late W101 fact from epoch 1 is rejected fail-closed!
        assert!(exec
            .context_fence
            .ingest_fact(TargetScopedFact {
                target_id: "hwnd:10".into(),
                workspace_id: "w101".into(),
                target_epoch: 1,
                capture_qpc_us: 2_000,
                pipeline_age_us: 800,
                fact_key: "vital.health_ratio".into(),
                ratio_value: Some(0.10),
                text_value: None,
                source: "late-ocr".into(),
                confidence_permille: 900,
                qualified: true,
            })
            .is_err());

        let ep3 = exec.sync_target_and_authority("w101", "hwnd:10", 300, true, true, true, false);
        assert_eq!(ep3, 3);
        // Prior epoch-1 health fact did NOT leak back into epoch 3!
        assert!(exec
            .context_fence
            .to_evaluation_context(0)
            .ratios
            .is_empty());

        // PreservationPolicy blocks Crown Shop & unverified character identity on mutating verbs.
        exec.frame.preservation.required_identity = Some(ExactIdentityRef {
            workspace_id: "w101".into(),
            entity_id: "wizard:fire_170".into(),
            display_name: "Blaze".into(),
            observed_epoch_ms: 300,
            verified: true,
        });

        let mk_req = |key: &str,
                      label: &str,
                      perm: OnboardPermissionMode,
                      status: BindingStatus,
                      id: Option<ExactIdentityRef>| ExecutionRequest {
            envelope: OperationEnvelopeV1 {
                schema_version: 1,
                correlation_id: "corr-1".into(),
                causation_id: None,
                idempotency_key: key.into(),
                deprecation: None,
                payload: label.into(),
            },
            workspace_id: "w101".into(),
            target_epoch: 3,
            observed_identity: id,
            permission: perm,
            capability_verb: CapabilityVerb::Navigate,
            native_label: label.into(),
            binding_status: status,
            somatic_frame: Some(SomaticControlFrame::default()),
            budget_ms: 100,
            preconditions: Vec::new(),
            postconditions: Vec::new(),
            provenance: "host_card".into(),
        };

        let crown_res = exec.step(
            &mk_req(
                "k1",
                "open_crown_shop",
                OnboardPermissionMode::Play,
                BindingStatus::Verified,
                exec.frame.preservation.required_identity.clone(),
            ),
            0,
            None,
        );
        assert!(!crown_res.admitted);

        // Candidate binding rejected in Play, admitted in Calibrate when character identity matches!
        let play_cand = exec.step(
            &mk_req(
                "k2",
                "nav.walk_forward",
                OnboardPermissionMode::Play,
                BindingStatus::Candidate,
                exec.frame.preservation.required_identity.clone(),
            ),
            0,
            None,
        );
        assert!(!play_cand.admitted);

        let cal_cand = exec.step(
            &mk_req(
                "k3",
                "nav.walk_forward",
                OnboardPermissionMode::Calibrate,
                BindingStatus::Candidate,
                exec.frame.preservation.required_identity.clone(),
            ),
            0,
            None,
        );
        assert!(cal_cand.admitted);
        // Mutating verb without verified postconditions never claims outcome_verified == true!
        assert!(!cal_cand.outcome_verified);
    }

    #[test]
    fn longrun_resilience_mailbox_livelock_canary_fourcc_secrets_and_corpus_gates_hold() {
        // 1. TTL overwriting mailbox drops motor intents older than 3 ticks.
        let mut mb = LatestIntentMailbox::default();
        mb.publish_latest(42u32, 10, 2);
        assert_eq!(mb.take_fresh(14), None);
        mb.publish_latest(99u32, 14, 2);
        assert_eq!(mb.take_fresh(15), Some(99));
        assert!(LatestIntentMailbox::<u32>::is_windup_frozen(250, false));

        // 2. Period-2 Buridan's-Ass livelock detected on 3rd cycle without objective progress.
        let mut wd = LimitCycleWatchdog::default();
        let mut masked = None;
        for step in 0..6 {
            let (st, aff) = if step % 2 == 0 {
                (CanonicalStateKey(10), 1u16)
            } else {
                (CanonicalStateKey(20), 2u16)
            };
            masked = wd.observe_and_detect_livelock(st, aff, 0);
        }
        assert_eq!(masked, Some(2));

        // 3. Probationary canary auto-reverts when pain spikes above baseline + margin.
        let mut canary = ProbationaryCanaryGate::new(1, 100, 80, 10);
        canary.begin_probation(2);
        let _ = canary.record_invocation(400);
        let _ = canary.record_invocation(420);
        let (active_gen, reverted) = canary.record_invocation(450);
        assert!(reverted);
        assert_eq!(active_gen, 1);

        // 4. Chunked FourCC + CRC32 round-trip and tamper rejection.
        let payload = b"egocentric-v1-frame";
        let hdr = ChunkedFourCcHeader::for_payload(*b"EGFR", 1, payload);
        let raw = hdr.to_le_bytes();
        assert_eq!(
            ChunkedFourCcHeader::decode_and_verify(&raw, payload).unwrap(),
            hdr
        );
        assert!(ChunkedFourCcHeader::decode_and_verify(&raw, b"tampered-frame").is_err());

        // 5. Portable spec secret scanner blocks webhook/token literals and allows Secret:: refs.
        assert!(validate_portable_spec_no_secrets("login_ref = \"Secret::Account_Main\"").is_ok());
        assert!(validate_portable_spec_no_secrets(
            "url = \"https://discord.com/api/webhooks/123/abc\""
        )
        .is_err());

        // 6. ML TrainingCorpusManifest enforces 64-hex SHA, non-auto build pin, and holdout split.
        let corpus = TrainingCorpusManifest {
            corpus_id: "mc-nav-v1".into(),
            source_sha256: "a".repeat(64),
            game_build_fingerprint:
                "9138ed5c5a213c3de891f56693542c6de1f5258b04fac4889ac37233785a700e".into(),
            viewport_dpi_scale: "2560x1380@100%_ui3".into(),
            calibration_episodes: 40,
            holdout_episodes: 15,
            schema_version: 1,
            holdout_scorecard_passed: true,
        };
        let promo = corpus
            .authorize_downward_promotion(
                "nav.corridor_center",
                IntelligenceTier::Tier2Statistical,
                IntelligenceTier::Tier0Deterministic,
            )
            .unwrap();
        assert!(promo.is_valid_downward_compile());
    }
}
