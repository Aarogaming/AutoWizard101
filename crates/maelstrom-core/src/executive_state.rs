//! `executive_state`: Single Unified Executive Operating-State Loop (`ExecutiveFrame`,
//! `ExecutionRequest` / `ExecutionResult`), Target-Scoped Context Epoch Fence, Character
//! `PreservationPolicy`, Long-Run Resilience Guards, Chunked `.mpck` FourCC Versioning, ML Holdout
//! Corpus Gate, 3-Stream Vibe-Compiler (`VibeDirective` -> `JobCardSpec` / `GambitReceipt`), and
//! Tri-Plane Conversational Agency (`FourthWallOperator`, `DiegeticNpc`, `PeerPlayerSocial`)
//! (`PROP-EXECUTIVE-CONSOLIDATION-01`, `PROP-LONGRUN-RESILIENCE-01`,
//! `PROP-WIN11-COMMISSIONING-SAFEGUARDS-01`, `PROP-VIBE-COMPILER-DIALOGUE-01`).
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
use crate::gamer_cognition::{
    AutonomyTier, BarkIntent, DirectorCue, IntentAllocation, ProtagonistHomeostasis, RealityMode,
    SurvivalPriorityTier,
};
use crate::intelligence_ladder::{CompiledIntelligencePromotion, IntelligenceTier};
use crate::ladder_logic::{CompareOp, LadderCoil, LadderContact, LadderRung};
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
            "vibe-directive",
            "npc-or-social-dialogue",
        ],
        outputs: &[
            "executive-frame",
            "execution-result",
            "canary-verdict",
            "chunk-fourcc-header",
            "job-card-spec",
            "gambit-receipt",
            "conversational-decision",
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

    /// Projects active epoch-verified facts into a PLC scalar tag map for `LadderContact` checks.
    #[must_use]
    pub fn to_plc_tag_map(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for (k, fact) in &self.facts {
            if let Some(r) = fact.ratio_value {
                out.insert(k.clone(), r);
            } else if let Some(ref txt) = fact.text_value {
                let marker = if txt.trim().is_empty() || txt.eq_ignore_ascii_case("false") {
                    0.0
                } else {
                    1.0
                };
                out.insert(k.clone(), marker);
            }
        }
        out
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

/// Operator bug/behavior report or visual lasso pinned to a replay/dashcam tick
/// (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationPin {
    /// Monotonic replay or dashcam tick identifier (e.g. `84_120`).
    pub tick_id: u64,
    /// Optional normalized `(x, y, width, height)` region lassoed via `Alt` on Hypervisor Glass.
    pub spatial_roi_norm: Option<(f32, f32, f32, f32)>,
    /// Optional Set-of-Mark UI anchor ID (e.g. `"[A7]"`).
    pub set_of_mark_anchor: Option<String>,
    /// Operator plain-English annotation attached to the pin.
    pub operator_note: String,
}

/// Multimodal 3-stream operator bundle (`Intent + Recording + Observation`) fed to the frontend
/// Vibe-Compiler (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VibeDirective {
    /// Monotonic directive sequence number.
    pub directive_id: u64,
    /// Target workspace slug (e.g. `"skyrim"`, `"w101"`, `"minecraft"`).
    pub workspace_id: String,
    /// Plain-English voice transcript or typed operator intent.
    pub natural_intent: String,
    /// Optional Dashcam / Co-Pilot `.mpck` tick span (`(start_tick, end_tick)`).
    pub attached_recording_span: Option<(u64, u64)>,
    /// Optional pinned observation or fault-clip annotation.
    pub player_report_pin: Option<ObservationPin>,
}

/// Terminal disposition executed when a [`JobCardSpec`] satisfies its completion or TTL stop rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompletionAction {
    /// Park cleanly in native Idle on the Hypervisor Glass and release all keys.
    HoldIdleOnGlass,
    /// Navigate back to the workspace's safe hub/anchor before parking.
    ReturnToSafeAnchor,
    /// Trigger verified safe save-and-close flow back to `DesktopMetaSpace`.
    SaveAndExitToDesktop,
}

/// Bounded stop, recovery, and social-interruption policy compiled into every [`JobCardSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobStopPolicy {
    /// Hard wall-clock runtime budget in minutes (`0` = single-pass bounded trial).
    pub max_wall_minutes: u16,
    /// Maximum consecutive watchdog recoveries permitted before halting and breaking fourth wall.
    pub max_consecutive_recoveries: u8,
    /// Pause and notify operator whenever a direct player whisper or social prompt arrives.
    pub pause_on_social_or_whisper: bool,
    /// Clean shutdown/park behavior on completion.
    pub on_complete: CompletionAction,
}

impl Default for JobStopPolicy {
    fn default() -> Self {
        Self {
            max_wall_minutes: 15,
            max_consecutive_recoveries: 3,
            pause_on_social_or_whisper: true,
            on_complete: CompletionAction::HoldIdleOnGlass,
        }
    }
}

/// One deterministic `JSR` stage inside a compiled [`JobCardSpec`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobStage {
    /// Human-readable stage label (`"Corridor_Patrol"`, `"Counter_Purple_Slam"`).
    pub stage_name: String,
    /// Target sub-deck or capability identifier.
    pub active_deck_id: String,
    /// Newly distilled PLC rungs from attached `.mpck` recordings (clamped to `Candidate`/Shadow).
    pub attached_draft_rungs: Vec<LadderRung>,
    /// Observable postcondition required to advance past this stage.
    pub exit_confirm_contact: LadderContact,
    /// Maximum ticks permitted inside this stage before watchdog escalation.
    pub max_duration_ticks: u32,
}

/// Compiled, zero-LLM-in-hot-loop deterministic Job Card executed through [`HostExecutive`]
/// (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobCardSpec {
    /// Stable compiled job identifier.
    pub job_id: u64,
    /// Target workspace slug (fenced against `TargetContextFence`).
    pub target_workspace_id: String,
    /// Requested Marionette detent ceiling (clamped to workspace `max_allowed_detent`).
    pub requested_detent: u8,
    /// Promotion tier (`Candidate` on initial compile; `Play` dispatches only `Verified`).
    pub binding_status: BindingStatus,
    /// VVT / homeostatic stance weights compiled from operator priorities.
    pub stance_override: IntentAllocation,
    /// Ordered sequence of deterministic sub-deck stages.
    pub stages: Vec<JobStage>,
    /// Negative constraints (`"don't touch iron armor"`) compiled into PLC veto contacts.
    pub hard_inhibits: Vec<LadderContact>,
    /// Completion, recovery-cap, and whisper-pause policy.
    pub stop_policy: JobStopPolicy,
}

/// `"Show-Me"` 1-click grounding micro-prompt emitted when a plain-English noun or threshold has
/// no verified match in the workspace tag registry (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmbiguityPin {
    /// Monotonic pin identifier within the compilation batch.
    pub pin_id: u64,
    /// Original plain-English clause that contained the ungrounded reference.
    pub clause_text: String,
    /// Extracted ungrounded noun or phrase (e.g. `"alchemy ingredients"`).
    pub unresolved_symbol: String,
    /// Suggested canonical tag identifier once grounded (e.g. `"loot.alchemy_ingredients"`).
    pub suggested_tag: String,
    /// Fourth-wall micro-prompt rendered as a 1-click pill on the Hypervisor Glass.
    pub prompt_to_operator: String,
}

/// Bidirectional 4-line Plain-English readback + Shadow dry-run receipt (`GambitReceipt`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GambitReceipt {
    /// Line 1: Target workspace, effective detent ceiling, and binding tier.
    pub target_line: String,
    /// Line 2: Plain-English tactical stance summary (`IntentAllocation`).
    pub stance_line: String,
    /// Line 3: Active negative constraints (`XIO` / `Compare` inhibits).
    pub inhibit_line: String,
    /// Line 4: Completion, TTL, and social-whisper stop rule.
    pub stop_line: String,
    /// Number of historical `.mpck` / shadow tag frames evaluated during dry-run.
    pub shadow_frames_tested: u32,
    /// Number of shadow frames that satisfied safety inhibits without violation.
    pub shadow_frames_matched: u32,
    /// Original requested detent if clamped downward by workspace anti-cheat/detent ceiling.
    pub detent_clamped_from: Option<u8>,
    /// Syntax, secret-leak, or safety-floor errors detected during compilation.
    pub syntax_or_safety_violations: Vec<String>,
}

/// Audience boundary separating Maelstrom's three conversational channels
/// (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversationAudiencePlane {
    /// Breaking the fourth wall: Maelstrom <-> Human Operator on Hypervisor Glass / Mobile.
    FourthWallOperator,
    /// Diegetic world interaction: Maelstrom <-> In-game NPCs, Quest Givers, and Dialogue Trees.
    DiegeticNpc,
    /// Multiplayer social surface: Maelstrom <-> Other Human Players (chat, whispers, emotes).
    PeerPlayerSocial,
}

/// Cause for Maelstrom initiating a fourth-wall turn with the human operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FourthWallTriggerReason {
    /// Ungrounded noun or underspecified goal in an operator `VibeDirective`.
    ClarifyAmbiguousIntent,
    /// Branching NPC dialogue carries irreversible/costly impact or tied goal utility.
    ConfirmCostlyNpcChoice,
    /// Another player whispered, invited, or directly interacted with the avatar.
    PeerSocialOrWhisperReceived,
    /// Moderator/GM message or human-presence check detected (unconditional hard pause!).
    ModerationOrHumanCheckAlert,
    /// Repeated physical snag, livelock mask, or probationary canary auto-rollback explained.
    RepeatedSnagOrCanaryRollback,
}

/// Structured fourth-wall conversational turn surfaced to the operator on Hypervisor Glass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FourthWallTurn {
    /// Monotonic conversational turn ID.
    pub turn_id: u64,
    /// Originating world plane (`FourthWallOperator`, `DiegeticNpc`, or `PeerPlayerSocial`).
    pub originating_plane: ConversationAudiencePlane,
    /// Structured trigger reason.
    pub reason: FourthWallTriggerReason,
    /// Concise plain-English question or report from the Steward.
    pub steward_message: String,
    /// 1-click quick-reply pills rendered on the Glass (`"Bind via Alt-Lasso"`, `"Pause & Reply"`).
    pub suggested_quick_replies: Vec<String>,
    /// When `true`, mutating dispatch stays paused until the operator answers.
    pub requires_pause_until_answered: bool,
}

/// One selectable option in an observed in-game NPC dialogue tree (`DiegeticNpc` plane).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcDialogueOption {
    /// Zero-based choice index in the visible dialogue list.
    pub option_index: usize,
    /// Set-of-Mark or UI widget anchor identifier (e.g. `"[A3]"`).
    pub anchor_id: String,
    /// Observed option text via OCR or Marionette UI tree.
    pub label_text: String,
    /// Optional normalized semantic tag (`"quest.accept"`, `"crown_shop"`, `"quest.abandon"`).
    pub semantic_tag: Option<String>,
    /// `true` when selecting this branch spends currency, mutates alliances, or cannot be undone.
    pub is_irreversible_or_costly: bool,
}

/// Observed NPC dialogue frame presented to [`HostExecutive::evaluate_npc_dialogue_turn`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcDialogueObservation {
    /// Observed speaker name (e.g. `"Headmaster Ambrose"`, `"Lucan Valerius"`).
    pub npc_name: String,
    /// Observed NPC prompt or quest text.
    pub utterance_text: String,
    /// Branching response choices; empty when the box is a linear `"Continue / Space"` prompt.
    pub options: Vec<NpcDialogueOption>,
}

/// Deterministic decision for an in-world NPC dialogue turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpcDialogueDecision {
    /// Advance a linear non-branching dialogue box (`act.communicate.advance_dialogue`).
    AdvanceLinearPrompt {
        /// Reason linear advance is safe.
        rationale: String,
    },
    /// Select one verified-safe, goal-aligned branching option.
    SelectOption {
        /// Selected zero-based option index.
        option_index: usize,
        /// Target Set-of-Mark / widget anchor ID.
        anchor_id: String,
        /// Plain-English justification recorded in telemetry.
        rationale: String,
    },
    /// Pause and ask the human operator across the fourth wall to choose between costly/ambiguous branches.
    EscalateToFourthWall(FourthWallTurn),
    /// Reject all choices and close/back out because every option violates `PreservationPolicy` or `hard_inhibits`.
    VetoAndClose {
        /// Safety policy that vetoed the dialogue modal.
        reason: String,
    },
}

/// Category of multiplayer social signal observed on the `PeerPlayerSocial` plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocialEventKind {
    /// Direct 1-on-1 whisper / tell from another player.
    DirectWhisper,
    /// Group, party, or guild channel message mentioning or addressing the player.
    PartyOrGuildChat,
    /// Incoming trade, duel, friend, or group invite modal.
    TradeOrPartyInvite,
    /// Local proximity chat or directed emote near the avatar.
    ProximityChatOrEmote,
    /// Moderator/GM message or anti-bot / `"are you human?"` verification prompt.
    ModerationOrGmPrompt,
}

/// Strict policy bounding how Maelstrom handles `PeerPlayerSocial` events (never unconstrained LLM chat).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocialAutonomyPolicy {
    /// Default safe mode: never transmit chat; pause cleanly (once out of lethal melee) and notify operator.
    SilentPauseAndNotify,
    /// Ignore ambient proximity/zone chatter; still pause and notify on whispers, invites, and GM prompts.
    IgnoreNonDirectNoise,
    /// Permit only exact workspace-approved quick-chat/emote tokens (e.g. Menu Chat `"ty!"`, `"brb"`, `"wave"`);
    /// still unconditionally pauses for human takeover on any GM/human-verification check.
    BoundedCannedQuickChat {
        /// Exact allow-listed phrases or emote IDs permitted for outbound social acknowledgment.
        allowed_phrases: Vec<String>,
    },
}

impl Default for SocialAutonomyPolicy {
    fn default() -> Self {
        Self::SilentPauseAndNotify
    }
}

/// Observed multiplayer social event evaluated on the `PeerPlayerSocial` plane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocialObservation {
    /// Display name or handle of the other player / sender.
    pub sender_display_name: String,
    /// Social channel / event classification.
    pub kind: SocialEventKind,
    /// Observed message or invite text.
    pub message_text: String,
    /// `true` when the avatar is currently inside active lethal combat (deferring pause until safe anchor).
    pub currently_in_lethal_combat: bool,
}

/// Deterministic safety-gated response to a `PeerPlayerSocial` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocialTurnDecision {
    /// Unconditional hard pause + immediate fourth-wall alert for human takeover (GM / human-check rule).
    HardPauseForHumanVerification(FourthWallTurn),
    /// Out-of-combat whisper/invite pause + fourth-wall notification to operator.
    ImmediatePauseAndNotify(FourthWallTurn),
    /// Mid-combat whisper: hold survival reflex until safe anchor, while immediately alerting operator.
    DeferPauseUntilSafeThenNotify(FourthWallTurn),
    /// Emit one allow-listed quick-chat/emote token and optionally log a non-blocking fourth-wall note.
    SendApprovedQuickChat {
        /// Verified member of `allowed_phrases` containing zero secrets.
        phrase: String,
        /// Optional fourth-wall summary note for the operator feed.
        notify_operator: Option<FourthWallTurn>,
    },
    /// Ignore ambient non-direct chatter without interrupting execution.
    ObserveSilently,
}

fn sanitize_symbol_to_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn match_known_tag(symbol_slug: &str, known_tags: &[String]) -> Option<String> {
    if symbol_slug.is_empty() {
        return None;
    }
    for tag in known_tags {
        let norm_tag = sanitize_symbol_to_slug(tag);
        if norm_tag == symbol_slug
            || norm_tag.ends_with(&format!("_{symbol_slug}"))
            || symbol_slug.contains(&norm_tag) && norm_tag.len() >= 4
        {
            return Some(tag.clone());
        }
    }
    None
}

fn format_contact_plain_english(c: &LadderContact) -> String {
    match c {
        LadderContact::Xio { tag } => format!("Avoid {tag}"),
        LadderContact::Xic { tag } => format!("Require {tag}"),
        LadderContact::Compare { tag, op, threshold } => {
            let sym = match op {
                CompareOp::Equal => "==",
                CompareOp::NotEqual => "!=",
                CompareOp::Greater => ">",
                CompareOp::GreaterEqual => ">=",
                CompareOp::Less => "<",
                CompareOp::LessEqual => "<=",
            };
            format!("{tag} {sym} {threshold:.2}")
        }
        LadderContact::CompareTags { tag, op, other } => {
            format!("{tag} {} {other}", op.symbol())
        }
    }
}

/// Reverse Vibe-Compiler: deterministically renders any [`JobCardSpec`] (including manual operator
/// edits to PLC rungs, timers, `Xio` contacts, or `IntentAllocation` sliders) back into a 4-line
/// Plain-English [`GambitReceipt`] (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[must_use]
pub fn describe_job_card_in_plain_english(
    spec: &JobCardSpec,
    shadow_frames_tested: u32,
    shadow_frames_matched: u32,
    detent_clamped_from: Option<u8>,
    syntax_or_safety_violations: Vec<String>,
) -> GambitReceipt {
    let clamp_note = match detent_clamped_from {
        Some(orig) => format!(" [clamped from Detent {orig}]"),
        None => String::new(),
    };
    let target_line = format!(
        "Target: {} (Detent {}{} · {:?} · {} stage(s))",
        spec.target_workspace_id,
        spec.requested_detent,
        clamp_note,
        spec.binding_status,
        spec.stages.len()
    );

    let persona = if spec.stance_override.survival >= 0.80 && spec.stance_override.speed <= 0.65 {
        "Cautious Preservation"
    } else if spec.stance_override.speed >= 0.75 {
        "Aggressive Tempo"
    } else if spec.stance_override.yield_greed >= 0.75 {
        "Resource Gatherer"
    } else {
        "Balanced Standard"
    };
    let mut draft_timer_notes = Vec::new();
    for st in &spec.stages {
        for rung in &st.attached_draft_rungs {
            for coil in &rung.coils {
                if let LadderCoil::Ton {
                    timer_tag,
                    preset_ms,
                    ..
                } = coil
                {
                    draft_timer_notes.push(format!("{timer_tag} TON({preset_ms:.0}ms)"));
                }
            }
        }
    }
    let timer_suffix = if draft_timer_notes.is_empty() {
        String::new()
    } else {
        format!(" · Timers: {}", draft_timer_notes.join(", "))
    };
    let stance_line = format!(
        "Stance: {persona} (Survival {:.0}% · Speed {:.0}% · Greed {:.0}%{})",
        spec.stance_override.survival * 100.0,
        spec.stance_override.speed * 100.0,
        spec.stance_override.yield_greed * 100.0,
        timer_suffix
    );

    let inhibit_line = if spec.hard_inhibits.is_empty() {
        String::from("Inhibit (XIO): Standard PreservationPolicy keep-outs only")
    } else {
        let parts: Vec<String> = spec
            .hard_inhibits
            .iter()
            .map(format_contact_plain_english)
            .collect();
        format!("Inhibit (XIO): {}", parts.join(" && "))
    };

    let whisper_note = if spec.stop_policy.pause_on_social_or_whisper {
        "Pause on Whisper"
    } else {
        "Ignore Chat"
    };
    let stop_line = format!(
        "Stop When: Stage Confirm OR {}m elapsed · {} · On Complete: {:?}",
        spec.stop_policy.max_wall_minutes, whisper_note, spec.stop_policy.on_complete
    );

    GambitReceipt {
        target_line,
        stance_line,
        inhibit_line,
        stop_line,
        shadow_frames_tested,
        shadow_frames_matched,
        detent_clamped_from,
        syntax_or_safety_violations,
    }
}

fn extract_minutes_from_text(lower: &str) -> Option<u16> {
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    for pair in tokens.windows(2) {
        if pair[1].starts_with("min") || pair[1] == "m" {
            if let Ok(mins) = pair[0]
                .trim_matches(|c: char| !c.is_ascii_digit())
                .parse::<u16>()
            {
                if mins > 0 {
                    return Some(mins.min(720));
                }
            }
        }
    }
    None
}

/// Deterministic 3-Stream Frontend Vibe-Compiler (`Intent + Recording + Observation -> JobCardSpec`)
/// with Shadow dry-run verification and automatic `"Show-Me"` [`AmbiguityPin`] extraction
/// (`PROP-VIBE-COMPILER-DIALOGUE-01`).
#[must_use]
pub fn compile_vibe_directive(
    directive: &VibeDirective,
    known_tags: &[String],
    max_allowed_detent: u8,
    requested_detent: u8,
    shadow_tag_frames: &[BTreeMap<String, f64>],
) -> (JobCardSpec, GambitReceipt, Vec<AmbiguityPin>) {
    let mut violations = Vec::new();
    if let Err(secret_err) = validate_portable_spec_no_secrets(&directive.natural_intent) {
        violations.push(secret_err);
    }

    let effective_detent = requested_detent.min(max_allowed_detent);
    let detent_clamped_from = if requested_detent > max_allowed_detent {
        Some(requested_detent)
    } else {
        None
    };

    let lower = directive.natural_intent.to_ascii_lowercase();
    let mut stance = IntentAllocation::default();
    if lower.contains("health above half")
        || lower.contains("keep health")
        || lower.contains("smooth")
        || lower.contains("careful")
        || lower.contains("clean")
    {
        stance.survival = 0.85;
    }
    if lower.contains("push faster") || lower.contains("too timid") || lower.contains("rush") {
        stance.speed = 0.82;
    }
    if lower.contains("grab ") || lower.contains("loot ") || lower.contains("farm ") {
        stance.yield_greed = 0.75;
    }
    if lower.contains("sneak") || lower.contains("stealth") {
        stance.stealth = 0.85;
    }

    let mut stop_policy = JobStopPolicy::default();
    if let Some(mins) = extract_minutes_from_text(&lower) {
        stop_policy.max_wall_minutes = mins;
    }
    if lower.contains("whisper") || lower.contains("talks to me") {
        stop_policy.pause_on_social_or_whisper = true;
    }
    if lower.contains("save and close") || lower.contains("save and exit") {
        stop_policy.on_complete = CompletionAction::SaveAndExitToDesktop;
    } else if lower.contains("safe zone") || lower.contains("safe anchor") {
        stop_policy.on_complete = CompletionAction::ReturnToSafeAnchor;
    }

    let mut hard_inhibits = Vec::new();
    let mut ambiguity_pins = Vec::new();
    let mut next_pin_id = 1u64;

    if lower.contains("health above half") || lower.contains("50%") {
        hard_inhibits.push(LadderContact::Compare {
            tag: String::from(crate::tag_db::TAG_SYS_HEALTH_PCT),
            op: CompareOp::GreaterEqual,
            threshold: 0.50,
        });
    }

    // Split clauses on common natural delimiters to extract negative constraints & target nouns.
    let normalized_clauses = lower
        .replace("—", ";")
        .replace("--", ";")
        .replace(" and ", ";")
        .replace(" then ", ";")
        .replace(',', ";");

    for raw_clause in normalized_clauses.split(';') {
        let clause = raw_clause.trim();
        if clause.is_empty() {
            continue;
        }
        // Negative inhibit patterns: "don't touch X", "do not loot X", "skip X", "stop checking X", "avoid X".
        let neg_prefixes = [
            "don't touch ",
            "dont touch ",
            "don't loot ",
            "do not touch ",
            "do not loot ",
            "stop checking ",
            "stay out of ",
            "skip ",
            "avoid ",
        ];
        let mut handled_neg = false;
        for pref in neg_prefixes {
            if let Some(rest) = clause.strip_prefix(pref) {
                let target_phrase = rest.split(" because ").next().unwrap_or(rest).trim();
                let slug = sanitize_symbol_to_slug(target_phrase);
                if !slug.is_empty() {
                    if let Some(matched_tag) = match_known_tag(&slug, known_tags) {
                        hard_inhibits.push(LadderContact::Xio { tag: matched_tag });
                    } else {
                        let provisional = format!("ungrounded.inhibit.{slug}");
                        hard_inhibits.push(LadderContact::Xio {
                            tag: provisional.clone(),
                        });
                        ambiguity_pins.push(AmbiguityPin {
                            pin_id: next_pin_id,
                            clause_text: String::from(clause),
                            unresolved_symbol: String::from(target_phrase),
                            suggested_tag: format!("item.{slug}"),
                            prompt_to_operator: format!(
                                "Click one example of '{}' on screen (or bind an existing tag) to enforce inhibit '{}'.",
                                target_phrase, provisional
                            ),
                        });
                        next_pin_id = next_pin_id.saturating_add(1);
                    }
                }
                handled_neg = true;
                break;
            }
        }
        if handled_neg {
            continue;
        }

        // Positive acquisition nouns ("grab X", "collect X", "loot X"): verify grounding in `known_tags`.
        for pos_pref in ["grab ", "collect ", "loot "] {
            if let Some(rest) = clause.strip_prefix(pos_pref) {
                let target_phrase = rest.split(" because ").next().unwrap_or(rest).trim();
                let slug = sanitize_symbol_to_slug(target_phrase);
                if !slug.is_empty() && match_known_tag(&slug, known_tags).is_none() {
                    ambiguity_pins.push(AmbiguityPin {
                        pin_id: next_pin_id,
                        clause_text: String::from(clause),
                        unresolved_symbol: String::from(target_phrase),
                        suggested_tag: format!("loot.{slug}"),
                        prompt_to_operator: format!(
                            "Mapped directive clause '{}', but '{}' is ungrounded. Click one on screen (`Alt`-lasso) to bind 'loot.{}'.",
                            clause, target_phrase, slug
                        ),
                    });
                    next_pin_id = next_pin_id.saturating_add(1);
                }
                break;
            }
        }
    }

    // Distill attached `.mpck` recording span or `ObservationPin` bug report into `Candidate` draft rungs.
    let mut draft_rungs = Vec::new();
    if let Some((start_tick, end_tick)) = directive.attached_recording_span {
        let mut rung = LadderRung::new(
            0,
            format!(
                "Distilled from .mpck span [{start_tick}..{end_tick}]: {}",
                directive.natural_intent
            ),
        );
        rung.contacts.push(LadderContact::Xic {
            tag: String::from("obs.audio.cue_triggered"),
        });
        rung.coils.push(LadderCoil::Ote {
            tag: String::from(crate::tag_db::TAG_CMD_HEAL_POTION),
        });
        draft_rungs.push(rung);
    }
    if let Some(ref pin) = directive.player_report_pin {
        let mut rung = LadderRung::new(
            draft_rungs.len(),
            format!(
                "Pinned report @ tick {}: {}",
                pin.tick_id, pin.operator_note
            ),
        );
        rung.contacts.push(LadderContact::Xic {
            tag: String::from("act.navigate.sprint"),
        });
        rung.coils.push(LadderCoil::Ton {
            timer_tag: String::from("timer.sprint_stabilize"),
            preset_ms: 180.0,
            accumulated_ms: 0.0,
        });
        draft_rungs.push(rung);
    }

    let stage = JobStage {
        stage_name: format!("{}_Primary_Stage", directive.workspace_id),
        active_deck_id: format!("deck.{}.main", directive.workspace_id),
        attached_draft_rungs: draft_rungs,
        exit_confirm_contact: LadderContact::Xic {
            tag: String::from(crate::tag_db::TAG_NAV_ARRIVED),
        },
        max_duration_ticks: u32::from(stop_policy.max_wall_minutes.max(1)).saturating_mul(3_600),
    };

    let spec = JobCardSpec {
        job_id: directive.directive_id,
        target_workspace_id: directive.workspace_id.clone(),
        requested_detent: effective_detent,
        binding_status: BindingStatus::Candidate,
        stance_override: stance,
        stages: alloc::vec![stage],
        hard_inhibits,
        stop_policy,
    };

    let tested = u32::try_from(shadow_tag_frames.len()).unwrap_or(u32::MAX);
    let mut matched = 0u32;
    for frame_tags in shadow_tag_frames {
        if spec.hard_inhibits.iter().all(|c| c.evaluate(frame_tags)) {
            matched = matched.saturating_add(1);
        }
    }

    let receipt =
        describe_job_card_in_plain_english(&spec, tested, matched, detent_clamped_from, violations);
    (spec, receipt, ambiguity_pins)
}

/// Resolves a `"Show-Me"` [`AmbiguityPin`] (`pin_id`) against `bound_tag`, replacing any
/// provisional placeholder tag inside `spec` and refreshing the Plain-English [`GambitReceipt`].
pub fn resolve_ambiguity_pin_on_job_card(
    spec: &mut JobCardSpec,
    pins: &mut Vec<AmbiguityPin>,
    pin_id: u64,
    bound_tag: &str,
) -> Result<GambitReceipt, String> {
    validate_portable_spec_no_secrets(bound_tag)?;
    let Some(pos) = pins.iter().position(|p| p.pin_id == pin_id) else {
        return Err(format!("ambiguity pin_id {pin_id} not found"));
    };
    let removed = pins.remove(pos);
    let slug = sanitize_symbol_to_slug(&removed.unresolved_symbol);
    let placeholder = format!("ungrounded.inhibit.{slug}");
    for contact in &mut spec.hard_inhibits {
        if let LadderContact::Xio { tag } = contact {
            if tag == &placeholder {
                *tag = String::from(bound_tag);
            }
        }
    }
    Ok(describe_job_card_in_plain_english(
        spec,
        0,
        0,
        None,
        Vec::new(),
    ))
}

/// Applies a mid-run conversational refinement delta (e.g., *"Too timid, push faster and stop
/// checking small urns"*) atomically onto an active [`JobCardSpec`] for bumpless live steering.
pub fn apply_vibe_refinement_delta(
    spec: &mut JobCardSpec,
    refinement_text: &str,
    known_tags: &[String],
) -> Result<(GambitReceipt, Vec<AmbiguityPin>), String> {
    validate_portable_spec_no_secrets(refinement_text)?;
    let synthetic = VibeDirective {
        directive_id: spec.job_id.saturating_add(1),
        workspace_id: spec.target_workspace_id.clone(),
        natural_intent: String::from(refinement_text),
        attached_recording_span: None,
        player_report_pin: None,
    };
    let (delta_spec, _, new_pins) = compile_vibe_directive(
        &synthetic,
        known_tags,
        spec.requested_detent,
        spec.requested_detent,
        &[],
    );
    let lower = refinement_text.to_ascii_lowercase();
    if lower.contains("push faster") || lower.contains("too timid") || lower.contains("rush") {
        spec.stance_override.speed = delta_spec.stance_override.speed;
    }
    if lower.contains("careful") || lower.contains("cautious") || lower.contains("safer") {
        spec.stance_override.survival = 0.90;
        spec.stance_override.speed = (spec.stance_override.speed * 0.75).clamp(0.20, 1.0);
    }
    for inh in delta_spec.hard_inhibits {
        if !spec.hard_inhibits.contains(&inh) {
            spec.hard_inhibits.push(inh);
        }
    }
    let receipt = describe_job_card_in_plain_english(spec, 0, 0, None, Vec::new());
    Ok((receipt, new_pins))
}

/// Compile-time deterministic `32-bit` FNV-1a hash interning `/umwelt/*` VFS paths
/// (`PROP-UMWELT-VFS-CEREBELLUM-01`).
#[must_use]
pub const fn umwelt_fnv1a_hash(path: &str) -> u32 {
    let bytes = path.as_bytes();
    let mut hash = 0x811C_9DC5u32;
    let mut i = 0usize;
    while i < bytes.len() {
        hash ^= bytes[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
}

/// Windows-NT-style typed capability ACL governing reads/writes on a `/umwelt/*` mount point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UmweltAccessAcl {
    /// Read-only sensor projection (`/umwelt/self/vitals`, `/umwelt/world/percepts`).
    ReadOnlySensor,
    /// Single-owner actuator device (`/umwelt/self/motor` — requires `Calibrate` or `Play` + lease).
    GuardedMotorSink,
    /// Validated contract hot-swap (`/umwelt/deck/active`, `/umwelt/gm/side_quests`).
    AtomicContractSlot,
    /// Append-only sub-vocal inner-monologue stream (`/umwelt/monologue/stream`).
    AppendMonologue,
}

/// Typed schema descriptor for one mounted path in the Plan 9 + Windows NT `/umwelt` Reality VFS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmweltMountDescriptor {
    /// Canonical `/umwelt/...` path string.
    pub path: &'static str,
    /// Compile-time interned `u32` FNV-1a path hash.
    pub path_id: u32,
    /// Rust contract schema name mounted at this node.
    pub rust_schema: &'static str,
    /// Access control rule enforced on callers.
    pub acl: UmweltAccessAcl,
}

/// Frozen mount table for Maelstrom's `/umwelt` Virtual Reality Filesystem
/// (`PROP-UMWELT-VFS-CEREBELLUM-01`).
pub const CANONICAL_UMWELT_MOUNTS: &[UmweltMountDescriptor] = &[
    UmweltMountDescriptor {
        path: "/umwelt/self/vitals",
        path_id: umwelt_fnv1a_hash("/umwelt/self/vitals"),
        rust_schema: "TargetScopedFact[vital.*]",
        acl: UmweltAccessAcl::ReadOnlySensor,
    },
    UmweltMountDescriptor {
        path: "/umwelt/self/motor",
        path_id: umwelt_fnv1a_hash("/umwelt/self/motor"),
        rust_schema: "SomaticControlFrame",
        acl: UmweltAccessAcl::GuardedMotorSink,
    },
    UmweltMountDescriptor {
        path: "/umwelt/self/homeostasis",
        path_id: umwelt_fnv1a_hash("/umwelt/self/homeostasis"),
        rust_schema: "ProtagonistHomeostasis",
        acl: UmweltAccessAcl::ReadOnlySensor,
    },
    UmweltMountDescriptor {
        path: "/umwelt/world/percepts",
        path_id: umwelt_fnv1a_hash("/umwelt/world/percepts"),
        rust_schema: "FixedSlice<RelativePercept>",
        acl: UmweltAccessAcl::ReadOnlySensor,
    },
    UmweltMountDescriptor {
        path: "/umwelt/glass/focus",
        path_id: umwelt_fnv1a_hash("/umwelt/glass/focus"),
        rust_schema: "ExecutiveAuthorityState",
        acl: UmweltAccessAcl::ReadOnlySensor,
    },
    UmweltMountDescriptor {
        path: "/umwelt/deck/active",
        path_id: umwelt_fnv1a_hash("/umwelt/deck/active"),
        rust_schema: "Option<JobCardSpec>",
        acl: UmweltAccessAcl::AtomicContractSlot,
    },
    UmweltMountDescriptor {
        path: "/umwelt/gm/side_quests",
        path_id: umwelt_fnv1a_hash("/umwelt/gm/side_quests"),
        rust_schema: "Vec<EpistemicSideQuest>",
        acl: UmweltAccessAcl::AtomicContractSlot,
    },
    UmweltMountDescriptor {
        path: "/umwelt/monologue/stream",
        path_id: umwelt_fnv1a_hash("/umwelt/monologue/stream"),
        rust_schema: "RingBuffer<String, 32>",
        acl: UmweltAccessAcl::AppendMonologue,
    },
];

/// Resolves a `/umwelt/*` path against [`CANONICAL_UMWELT_MOUNTS`], failing closed on unknown paths.
pub fn resolve_umwelt_mount(path: &str) -> Result<&'static UmweltMountDescriptor, String> {
    let h = umwelt_fnv1a_hash(path);
    for entry in CANONICAL_UMWELT_MOUNTS {
        if entry.path_id == h && entry.path == path {
            return Ok(entry);
        }
    }
    Err(format!("unmounted /umwelt path '{path}'"))
}

/// Validates write permission to a `/umwelt/*` mount point under active [`OnboardPermissionMode`]
/// and lease ownership.
pub fn check_umwelt_write_acl(
    path: &str,
    permission: OnboardPermissionMode,
    lease_held: bool,
) -> Result<&'static UmweltMountDescriptor, String> {
    let mount = resolve_umwelt_mount(path)?;
    match mount.acl {
        UmweltAccessAcl::ReadOnlySensor => Err(format!("mount '{}' is ReadOnlySensor", mount.path)),
        UmweltAccessAcl::GuardedMotorSink => {
            if permission == OnboardPermissionMode::Observe || !lease_held {
                Err(format!(
                    "mount '{}' requires Calibrate/Play permission and active single-owner lease",
                    mount.path
                ))
            } else {
                Ok(mount)
            }
        }
        UmweltAccessAcl::AtomicContractSlot | UmweltAccessAcl::AppendMonologue => Ok(mount),
    }
}

/// Categories of intrinsic curiosity quests authored by Maelstrom's `0.2–1.0 Hz` GameMaster layer
/// (`PROP-EPISTEMIC-GAMEMASTER-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestArchetype {
    /// Unvisited topological edge, doorway, or UI menu branch.
    FrontierCartography,
    /// Sparse Markov edge or bimodal outcome needing $N$ controlled experiments.
    MechanicHypothesisTest,
    /// High-salience unfamiliar entity or affordance beacon spotted in peripheral percepts.
    AnomalyInvestigation,
    /// Elevated efference/slip error requiring a brief safe-zone motor calibration drill.
    SomaticMasteryDrill,
    /// Resource bottleneck, inventory cap, or yield stagnation requiring a tactical pivot.
    StrategicRealignment,
}

/// Recovery/re-attachment rule executed when an [`EpistemicSideQuest`] finishes or aborts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetourResumePolicy {
    /// Rubber-band back to the exact breadcrumb where the detour started and resume parent `JobStage`.
    ReturnToBreadcrumb,
    /// Re-route dynamically from the new location toward the parent `JobStage` objective.
    DynamicReplanToMain,
    /// Pivot or reorder the parent `JobCardSpec` to `target_stage_idx` (`StrategicRealignment`).
    PivotParentJob {
        /// Zero-based stage index in `JobCardSpec::stages`.
        target_stage_idx: u8,
    },
}

/// Self-proposed Side-Quest or Campaign Re-Alignment Card authored by Maelstrom's GameMaster layer
/// (`PROP-EPISTEMIC-GAMEMASTER-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpistemicSideQuest {
    /// Monotonic side-quest identifier.
    pub quest_id: u64,
    /// Curiosity or campaign-pivot category.
    pub archetype: QuestArchetype,
    /// Short first-person GM/protagonist pitch (*"Peek unmapped east archway — low threat, ~35s"*).
    pub gm_pitch: String,
    /// Expected information gain or campaign payoff `[0..=65535]`.
    pub expected_info_gain_q16: u16,
    /// Backward-propagated Markov hazard estimate for this detour `[0..=65535]`.
    pub estimated_hazard_q16: u16,
    /// Hard time leash in ticks; aborts back to parent stage if exceeded.
    pub max_detour_ticks: u16,
    /// Hard spatial tether radius (`0..=65535` normalized); aborts if exceeded.
    pub max_tether_radius_norm: u16,
    /// Post-detour return or parent-pivot behavior.
    pub resume_policy: DetourResumePolicy,
}

/// Micro-autonomy budget governing when Maelstrom may self-approve an [`EpistemicSideQuest`]
/// versus pitching a toast on the Hypervisor Glass (`PROP-EPISTEMIC-GAMEMASTER-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuriosityAllowance {
    /// Maximum detour ticks eligible for autonomous execution (`0` = always ask operator).
    pub auto_approve_max_ticks: u16,
    /// Hard hazard ceiling (`0..=65535`, default `9_830` ≈ `15%`) for autonomous detours.
    pub auto_approve_max_hazard_q16: u16,
    /// Minimum primary vitality cushion (`0..=65535`, default `45_875` ≈ `70%`) required first.
    pub min_vitals_cushion_q16: u16,
}

impl Default for CuriosityAllowance {
    fn default() -> Self {
        Self {
            auto_approve_max_ticks: 1_800, // 30s @ 60 Hz
            auto_approve_max_hazard_q16: 9_830,
            min_vitals_cushion_q16: 45_875,
        }
    }
}

/// Outcome of presenting or stepping an [`EpistemicSideQuest`] on [`HostExecutive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SideQuestDisposition {
    /// Auto-approved within `TetheredExplorer` / `ProtagonistMce` `CuriosityAllowance` leash.
    AutoApprovedMicroDetour,
    /// Pitched as a non-blocking Glass toast awaiting operator `[Accept]` / `[Stay on Track]`.
    PitchedToastOnGlass,
    /// Suppressed because `AutonomyTier::StrictScript`, low vitals, or elevated hazard blocked it.
    SuppressedByHazardOrStrictLeash,
    /// Active detour tripped hazard, time, or radius tether and rubber-banded back to breadcrumb.
    AbortedRubberBandToBreadcrumb,
    /// Active detour completed cleanly inside its tether budget.
    CompletedWithinTether,
}

/// hot_path
///
/// Computes Risk-Adjusted Epistemic Hunger (`0..=65535`):
/// $$\text{Utility} = \frac{w_{\text{curiosity}} \cdot (\text{Novelty} + \text{MarkovUncertainty})}{\text{DetourSeconds} \cdot (1 + 4 \cdot \text{PropagatedHazard})}$$
/// Collapses automatically toward `0` when `propagated_hazard_q16` spikes, preventing suicidal curiosity.
#[must_use]
pub const fn compute_curiosity_utility_q16(
    curiosity_weight_q16: u16,
    novelty_q16: u16,
    markov_uncertainty_q16: u16,
    detour_ticks_60hz: u16,
    propagated_hazard_q16: u16,
) -> u16 {
    let info_sum = (novelty_q16 as u64) + (markov_uncertainty_q16 as u64);
    let weighted_num = ((curiosity_weight_q16 as u64) * info_sum) >> 16;
    let detour_sec = ((detour_ticks_60hz as u64) / 60) + 1;
    // `1.0 + 4.0 * hazard` scaled by 1024 (`1024 + ((hazard * 4096) >> 16)`).
    let hazard_denom_q10 = 1_024u64 + (((propagated_hazard_q16 as u64) * 4_096) >> 16);
    let raw = (weighted_num * 1_024) / (detour_sec * hazard_denom_q10);
    if raw > 65_535 {
        65_535
    } else {
        raw as u16
    }
}

/// hot_path
///
/// Diagnoses grinding burnout / campaign stagnation when both `d_yield_per_min_permille` and
/// `d_info_gain_per_min_permille` plateau below `threshold_permille` over `sustained_minutes >= 5`.
#[must_use]
pub const fn diagnose_campaign_stagnation(
    d_yield_per_min_permille: i16,
    d_info_gain_per_min_permille: i16,
    sustained_minutes: u16,
    threshold_permille: i16,
) -> bool {
    sustained_minutes >= 5
        && d_yield_per_min_permille <= threshold_permille
        && d_info_gain_per_min_permille <= threshold_permille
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
    /// Currently loaded deterministic `JobCardSpec` compiled from operator intent.
    pub active_job_card: Option<JobCardSpec>,
    /// Live bidirectional Plain-English receipt for `active_job_card`.
    pub latest_gambit_receipt: Option<GambitReceipt>,
    /// Pending `"Show-Me"` grounding pins awaiting 1-click operator binding.
    pub pending_ambiguity_pins: Vec<AmbiguityPin>,
    /// Active fourth-wall conversational turns surfaced to the operator.
    pub fourth_wall_inbox: Vec<FourthWallTurn>,
    /// Social autonomy & whisper-pause boundary on the `PeerPlayerSocial` plane.
    pub social_policy: SocialAutonomyPolicy,
    /// Active Guided-NPC / Main-Character autonomy leash (`PROP-PROTAGONIST-MCE-01`).
    pub autonomy_tier: AutonomyTier,
    /// Homeostatic protagonist needs bars (`combat_readiness`, `logistics_clutter`, `momentum`).
    pub homeostasis: ProtagonistHomeostasis,
    /// Micro-autonomy budget for GameMaster epistemic side-quests.
    pub curiosity_allowance: CuriosityAllowance,
    /// Currently executing tethered side-quest `(quest, elapsed_ticks)`.
    pub active_side_quest: Option<(EpistemicSideQuest, u16)>,
    /// Non-blocking GameMaster side-quest toast queue on the Hypervisor Glass.
    pub pitched_side_quests: Vec<EpistemicSideQuest>,
    /// Bounded 32-entry sub-vocal protagonist inner-monologue stream (`/umwelt/monologue/stream`).
    pub monologue_stream: Vec<String>,
    seen_idempotency_keys: Vec<String>,
    receipt_seq: u64,
    turn_seq: u64,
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
            active_job_card: None,
            latest_gambit_receipt: None,
            pending_ambiguity_pins: Vec::new(),
            fourth_wall_inbox: Vec::new(),
            social_policy: SocialAutonomyPolicy::default(),
            autonomy_tier: AutonomyTier::GuidedNpc,
            homeostasis: ProtagonistHomeostasis::default(),
            curiosity_allowance: CuriosityAllowance::default(),
            active_side_quest: None,
            pitched_side_quests: Vec::new(),
            monologue_stream: Vec::new(),
            seen_idempotency_keys: Vec::new(),
            receipt_seq: 0,
            turn_seq: 0,
        }
    }

    /// Appends a diegetic protagonist inner-monologue thought to `/umwelt/monologue/stream`
    /// (bounded 32-entry ring).
    pub fn record_monologue(&mut self, line: impl Into<String>) {
        if self.monologue_stream.len() >= 32 {
            self.monologue_stream.remove(0);
        }
        self.monologue_stream.push(line.into());
    }

    /// Applies an operator [`DirectorCue`] (`Alt+Click` spatial ping, squad bark, or leash shift)
    /// without cancelling the active overarching [`JobCardSpec`] (`PROP-PROTAGONIST-MCE-01`).
    pub fn apply_director_cue(&mut self, cue: DirectorCue) -> String {
        let note = match cue {
            DirectorCue::SetAutonomyLeash(tier) => {
                self.autonomy_tier = tier;
                format!("Autonomy leash set to {:?}.", tier)
            }
            DirectorCue::TacticalBark(bark) => {
                if let Some(ref mut job) = self.active_job_card {
                    match bark {
                        BarkIntent::HoldAndPrep => {
                            job.stance_override.survival = 0.92;
                            job.stance_override.speed = 0.25;
                        }
                        BarkIntent::PressAdvantage => {
                            job.stance_override.speed = 0.88;
                        }
                        BarkIntent::SweepAndLoot => {
                            job.stance_override.yield_greed = 0.88;
                        }
                        BarkIntent::DisengageToSafe => {
                            job.stance_override.survival = 0.98;
                            job.stance_override.yield_greed = 0.05;
                            self.active_side_quest = None;
                        }
                    }
                    self.latest_gambit_receipt = Some(describe_job_card_in_plain_english(
                        job,
                        0,
                        0,
                        None,
                        Vec::new(),
                    ));
                }
                format!("Director bark {:?} woven into active stance.", bark)
            }
            DirectorCue::ContextualPing {
                dist_norm_q16,
                yaw_q15,
                urgent,
            } => {
                if urgent {
                    self.active_side_quest = None;
                }
                format!(
                    "Director spatial ping (dist_q16={dist_norm_q16}, yaw_q15={yaw_q15}, urgent={urgent}) registered on Layer-1 bus."
                )
            }
        };
        self.record_monologue(note.clone());
        note
    }

    /// Evaluates a GameMaster-authored [`EpistemicSideQuest`] against [`AutonomyTier`] and
    /// [`CuriosityAllowance`], either auto-approving bounded micro-detours, pitching a Glass toast,
    /// or suppressing high-hazard distractions (`PROP-EPISTEMIC-GAMEMASTER-01`).
    pub fn evaluate_epistemic_side_quest(
        &mut self,
        quest: EpistemicSideQuest,
        current_vitals_q16: u16,
    ) -> SideQuestDisposition {
        if self.autonomy_tier == AutonomyTier::StrictScript
            || current_vitals_q16 < self.curiosity_allowance.min_vitals_cushion_q16
        {
            return SideQuestDisposition::SuppressedByHazardOrStrictLeash;
        }

        let within_micro_budget = self.curiosity_allowance.auto_approve_max_ticks > 0
            && quest.max_detour_ticks <= self.curiosity_allowance.auto_approve_max_ticks
            && quest.estimated_hazard_q16 <= self.curiosity_allowance.auto_approve_max_hazard_q16;

        match self.autonomy_tier {
            AutonomyTier::StrictScript => SideQuestDisposition::SuppressedByHazardOrStrictLeash,
            AutonomyTier::TetheredExplorer | AutonomyTier::ProtagonistMce
                if within_micro_budget =>
            {
                self.record_monologue(format!(
                    "Auto-taking micro-quest #{}: {}",
                    quest.quest_id, quest.gm_pitch
                ));
                self.active_side_quest = Some((quest, 0));
                SideQuestDisposition::AutoApprovedMicroDetour
            }
            AutonomyTier::ProtagonistMce
                if quest.estimated_hazard_q16
                    <= self
                        .curiosity_allowance
                        .auto_approve_max_hazard_q16
                        .saturating_mul(2) =>
            {
                self.record_monologue(format!(
                    "MCE protagonist initiative #{}: {}",
                    quest.quest_id, quest.gm_pitch
                ));
                self.active_side_quest = Some((quest, 0));
                SideQuestDisposition::AutoApprovedMicroDetour
            }
            _ => {
                if self.pitched_side_quests.len() >= 8 {
                    self.pitched_side_quests.remove(0);
                }
                self.record_monologue(format!(
                    "Pitching GM side-quest #{} on Glass: {}",
                    quest.quest_id, quest.gm_pitch
                ));
                self.pitched_side_quests.push(quest);
                SideQuestDisposition::PitchedToastOnGlass
            }
        }
    }

    /// Advances the active side-quest tether by `elapsed_ticks_delta`, immediately popping and
    /// rubber-banding back to the parent breadcrumb if time, spatial radius, or live hazard exceeds
    /// the contract leash.
    pub fn step_active_detour_tether(
        &mut self,
        elapsed_ticks_delta: u16,
        observed_hazard_q16: u16,
        observed_dist_norm_q16: u16,
        sample_completed: bool,
    ) -> Option<SideQuestDisposition> {
        let (quest, mut elapsed) = self.active_side_quest.take()?;
        elapsed = elapsed.saturating_add(elapsed_ticks_delta);
        let hazard_ceiling = self
            .curiosity_allowance
            .auto_approve_max_hazard_q16
            .max(quest.estimated_hazard_q16)
            .saturating_add(4_096);
        if elapsed > quest.max_detour_ticks
            || observed_dist_norm_q16 > quest.max_tether_radius_norm
            || observed_hazard_q16 > hazard_ceiling
        {
            self.record_monologue(format!(
                "Side-quest #{} tripped safety tether (ticks={}/{}, dist={}/{}, hazard={}) — rubber-banding to main spline.",
                quest.quest_id,
                elapsed,
                quest.max_detour_ticks,
                observed_dist_norm_q16,
                quest.max_tether_radius_norm,
                observed_hazard_q16
            ));
            return Some(SideQuestDisposition::AbortedRubberBandToBreadcrumb);
        }
        if sample_completed {
            self.record_monologue(format!(
                "Side-quest #{} sampled cleanly — resuming {:?}.",
                quest.quest_id, quest.resume_policy
            ));
            return Some(SideQuestDisposition::CompletedWithinTether);
        }
        self.active_side_quest = Some((quest, elapsed));
        None
    }

    /// Reads a typed summary projection from Maelstrom's `/umwelt/*` Virtual Reality Filesystem
    /// (`PROP-UMWELT-VFS-CEREBELLUM-01`).
    pub fn read_umwelt_projection(&self, path: &str) -> Result<String, String> {
        let mount = resolve_umwelt_mount(path)?;
        let summary = match mount.path {
            "/umwelt/self/vitals" => format!(
                "{{\"schema\":\"{}\",\"ratios\":{:?}}}",
                mount.rust_schema,
                self.context_fence.to_plc_tag_map()
            ),
            "/umwelt/self/homeostasis" => format!(
                "{{\"schema\":\"{}\",\"readiness_deficit_q16\":{},\"clutter_q16\":{},\"momentum_q16\":{}}}",
                mount.rust_schema,
                self.homeostasis.combat_readiness_deficit_q16,
                self.homeostasis.logistics_clutter_q16,
                self.homeostasis.narrative_momentum_urge_q16
            ),
            "/umwelt/glass/focus" => format!(
                "{{\"schema\":\"{}\",\"lease_held\":{},\"takeover_latched\":{},\"permission\":\"{:?}\"}}",
                mount.rust_schema,
                self.frame.lease_held,
                self.frame.takeover_latched,
                self.frame.permission
            ),
            "/umwelt/deck/active" => format!(
                "{{\"schema\":\"{}\",\"active_job_id\":{:?}}}",
                mount.rust_schema,
                self.active_job_card.as_ref().map(|j| j.job_id)
            ),
            "/umwelt/gm/side_quests" => format!(
                "{{\"schema\":\"{}\",\"active_detour\":{},\"pitched_count\":{}}}",
                mount.rust_schema,
                self.active_side_quest.is_some(),
                self.pitched_side_quests.len()
            ),
            "/umwelt/monologue/stream" => format!(
                "{{\"schema\":\"{}\",\"entries\":{}}}",
                mount.rust_schema,
                self.monologue_stream.len()
            ),
            _ => format!(
                "{{\"schema\":\"{}\",\"acl\":\"{:?}\"}}",
                mount.rust_schema, mount.acl
            ),
        };
        Ok(summary)
    }

    fn push_fourth_wall_turn(
        &mut self,
        originating_plane: ConversationAudiencePlane,
        reason: FourthWallTriggerReason,
        steward_message: String,
        suggested_quick_replies: Vec<String>,
        requires_pause_until_answered: bool,
    ) -> FourthWallTurn {
        self.turn_seq = self.turn_seq.saturating_add(1);
        let turn = FourthWallTurn {
            turn_id: self.turn_seq,
            originating_plane,
            reason,
            steward_message,
            suggested_quick_replies,
            requires_pause_until_answered,
        };
        if self.fourth_wall_inbox.len() >= 32 {
            self.fourth_wall_inbox.remove(0);
        }
        self.fourth_wall_inbox.push(turn.clone());
        turn
    }

    /// Compiles and loads a [`VibeDirective`] onto this executive, surfacing any ungrounded nouns
    /// as fourth-wall `"Show-Me"` turns before live `Play` can proceed.
    pub fn load_vibe_directive(
        &mut self,
        directive: &VibeDirective,
        known_tags: &[String],
        max_allowed_detent: u8,
        requested_detent: u8,
        shadow_tag_frames: &[BTreeMap<String, f64>],
    ) -> (GambitReceipt, Vec<AmbiguityPin>) {
        let (spec, receipt, pins) = compile_vibe_directive(
            directive,
            known_tags,
            max_allowed_detent,
            requested_detent,
            shadow_tag_frames,
        );
        self.frame.active_card = Some(format!("job:{}", spec.job_id));
        self.active_job_card = Some(spec);
        self.latest_gambit_receipt = Some(receipt.clone());
        self.pending_ambiguity_pins = pins.clone();
        for pin in &pins {
            let _ = self.push_fourth_wall_turn(
                ConversationAudiencePlane::FourthWallOperator,
                FourthWallTriggerReason::ClarifyAmbiguousIntent,
                pin.prompt_to_operator.clone(),
                alloc::vec![
                    format!("Bind '{}'", pin.suggested_tag),
                    String::from("Lasso on Glass (Alt)"),
                    String::from("Skip Clause"),
                ],
                true,
            );
        }
        (receipt, pins)
    }

    /// Evaluates an in-game NPC dialogue box (`DiegeticNpc` plane) under `PreservationPolicy` and
    /// active `JobCardSpec` inhibits, breaking the fourth wall when choices are costly or tied.
    pub fn evaluate_npc_dialogue_turn(
        &mut self,
        obs: &NpcDialogueObservation,
    ) -> NpcDialogueDecision {
        if obs.options.is_empty() {
            return NpcDialogueDecision::AdvanceLinearPrompt {
                rationale: format!("Linear dialogue prompt from '{}'", obs.npc_name),
            };
        }

        let mut inhibited_tags = Vec::new();
        if let Some(ref job) = self.active_job_card {
            for c in &job.hard_inhibits {
                if let LadderContact::Xio { tag } = c {
                    inhibited_tags.push(tag.to_ascii_lowercase());
                }
            }
        }

        let mut safe_candidates: Vec<&NpcDialogueOption> = Vec::new();
        let mut costly_candidates: Vec<&NpcDialogueOption> = Vec::new();

        for opt in &obs.options {
            let lower_txt = opt.label_text.to_ascii_lowercase();
            let lower_sem = opt
                .semantic_tag
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            let forbidden = self.frame.preservation.keep_out_enforced
                && (lower_txt.contains("crown")
                    || lower_txt.contains("buy crowns")
                    || lower_txt.contains("delete")
                    || lower_txt.contains("abandon")
                    || lower_txt.contains("purchase")
                    || lower_txt.contains("realms")
                    || lower_sem.contains("crown_shop")
                    || lower_sem.contains("delete")
                    || lower_sem.contains("purchase"));
            let job_inhibited = inhibited_tags.iter().any(|inh| {
                (!lower_sem.is_empty() && lower_sem.contains(inh)) || lower_txt.contains(inh)
            });
            if forbidden || job_inhibited {
                continue;
            }
            if opt.is_irreversible_or_costly {
                costly_candidates.push(opt);
            } else {
                safe_candidates.push(opt);
            }
        }

        if safe_candidates.len() == 1 && costly_candidates.is_empty() {
            let chosen = safe_candidates[0];
            return NpcDialogueDecision::SelectOption {
                option_index: chosen.option_index,
                anchor_id: chosen.anchor_id.clone(),
                rationale: format!(
                    "Selected single policy-safe NPC option '{}' ({})",
                    chosen.label_text, chosen.anchor_id
                ),
            };
        }

        if !costly_candidates.is_empty() || safe_candidates.len() > 1 {
            let mut replies = Vec::new();
            for c in safe_candidates.iter().chain(costly_candidates.iter()) {
                replies.push(format!("[{}] {}", c.anchor_id, c.label_text));
            }
            replies.push(String::from("Cancel / Close Dialogue"));
            let turn = self.push_fourth_wall_turn(
                ConversationAudiencePlane::DiegeticNpc,
                FourthWallTriggerReason::ConfirmCostlyNpcChoice,
                format!(
                    "NPC '{}' asks: \"{}\" — {} safe / {} costly branch(es) available. Which option should I take?",
                    obs.npc_name,
                    obs.utterance_text,
                    safe_candidates.len(),
                    costly_candidates.len()
                ),
                replies,
                true,
            );
            return NpcDialogueDecision::EscalateToFourthWall(turn);
        }

        NpcDialogueDecision::VetoAndClose {
            reason: format!(
                "All {} dialogue options from '{}' violated PreservationPolicy or JobCardSpec inhibits",
                obs.options.len(),
                obs.npc_name
            ),
        }
    }

    /// Evaluates a multiplayer social message/invite (`PeerPlayerSocial` plane), enforcing
    /// unconditional human handoff on moderator/human checks and combat-aware whisper pausing.
    pub fn evaluate_peer_social_turn(&mut self, obs: &SocialObservation) -> SocialTurnDecision {
        let lower_msg = obs.message_text.to_ascii_lowercase();
        let looks_like_human_check = obs.kind == SocialEventKind::ModerationOrGmPrompt
            || lower_msg.contains("are you a bot")
            || lower_msg.contains("you a bot?")
            || lower_msg.contains("verify human")
            || lower_msg.contains("[gm]")
            || lower_msg.contains("moderator");

        // Hard rule (`AGENTS.md`): never attempt to bluff, solve, or evade a human/GM verification check.
        if looks_like_human_check {
            self.frame.takeover_latched = true;
            let turn = self.push_fourth_wall_turn(
                ConversationAudiencePlane::PeerPlayerSocial,
                FourthWallTriggerReason::ModerationOrHumanCheckAlert,
                format!(
                    "Moderator / human-presence prompt from '{}': \"{}\". Automation latched to IDLE — take over directly in the game window.",
                    obs.sender_display_name, obs.message_text
                ),
                alloc::vec![String::from("I Took Over"), String::from("Stop Session")],
                true,
            );
            return SocialTurnDecision::HardPauseForHumanVerification(turn);
        }

        let job_pauses_on_whisper = self
            .active_job_card
            .as_ref()
            .map_or(true, |j| j.stop_policy.pause_on_social_or_whisper);

        let is_direct = matches!(
            obs.kind,
            SocialEventKind::DirectWhisper | SocialEventKind::TradeOrPartyInvite
        );

        match &self.social_policy {
            SocialAutonomyPolicy::IgnoreNonDirectNoise if !is_direct => {
                SocialTurnDecision::ObserveSilently
            }
            SocialAutonomyPolicy::BoundedCannedQuickChat { allowed_phrases }
                if !is_direct || !job_pauses_on_whisper =>
            {
                let candidate = allowed_phrases.first().cloned();
                if let Some(phrase) = candidate {
                    if validate_portable_spec_no_secrets(&phrase).is_ok() {
                        let note = self.push_fourth_wall_turn(
                            ConversationAudiencePlane::PeerPlayerSocial,
                            FourthWallTriggerReason::PeerSocialOrWhisperReceived,
                            format!(
                                "Social message from '{}': \"{}\" (acknowledged via canned token '{}').",
                                obs.sender_display_name, obs.message_text, phrase
                            ),
                            alloc::vec![String::from("Pause & Chat"), String::from("Continue")],
                            false,
                        );
                        return SocialTurnDecision::SendApprovedQuickChat {
                            phrase,
                            notify_operator: Some(note),
                        };
                    }
                }
                SocialTurnDecision::ObserveSilently
            }
            _ => {
                let turn = self.push_fourth_wall_turn(
                    ConversationAudiencePlane::PeerPlayerSocial,
                    FourthWallTriggerReason::PeerSocialOrWhisperReceived,
                    format!(
                        "Player '{}' sent {:?}: \"{}\". How would you like to respond?",
                        obs.sender_display_name, obs.kind, obs.message_text
                    ),
                    alloc::vec![
                        String::from("Take Over & Reply"),
                        String::from("Ignore & Resume"),
                        String::from("Save & Exit"),
                    ],
                    true,
                );
                if obs.currently_in_lethal_combat {
                    SocialTurnDecision::DeferPauseUntilSafeThenNotify(turn)
                } else {
                    SocialTurnDecision::ImmediatePauseAndNotify(turn)
                }
            }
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
            if self
                .active_job_card
                .as_ref()
                .is_some_and(|j| j.target_workspace_id != workspace_id)
            {
                self.active_job_card = None;
                self.frame.active_card = None;
            }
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

        // 4b. Active compiled JobCardSpec hard_inhibits (`Xio` / `Compare`) & unresolved AmbiguityPin gate.
        if req.capability_verb.is_mutating() {
            if !self.pending_ambiguity_pins.is_empty()
                && req.permission == OnboardPermissionMode::Play
            {
                return reject(
                    format!(
                        "JobCardSpec has {} unresolved 'Show-Me' AmbiguityPin(s); ground or skip before Play",
                        self.pending_ambiguity_pins.len()
                    ),
                    self.frame.epoch,
                    self.frame.degradation_detent,
                    receipt_id,
                );
            }
            if let Some(ref job) = self.active_job_card {
                let plc_tags = self.context_fence.to_plc_tag_map();
                for inh in &job.hard_inhibits {
                    if !inh.evaluate(&plc_tags) {
                        return reject(
                            format!(
                                "JobCardSpec hard_inhibit vetoed '{}': failed '{}'",
                                req.native_label,
                                format_contact_plain_english(inh)
                            ),
                            self.frame.epoch,
                            self.frame.degradation_detent,
                            receipt_id,
                        );
                    }
                }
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

    #[test]
    fn vibe_compiler_reverse_receipt_ambiguity_pin_and_tri_plane_dialogue_gates_hold() {
        let mut exec = HostExecutive::new();
        let _ = exec.sync_target_and_authority("skyrim", "hwnd:77", 500, true, true, true, false);

        let known_tags = alloc::vec![
            String::from("sys.health_pct"),
            String::from("item.heavy_iron_armor"),
            String::from("item.urn_small"),
        ];
        let mut frame_ok = BTreeMap::new();
        frame_ok.insert(String::from("sys.health_pct"), 0.80);
        frame_ok.insert(String::from("item.heavy_iron_armor"), 0.0);
        let mut frame_bad = BTreeMap::new();
        frame_bad.insert(String::from("sys.health_pct"), 0.80);
        frame_bad.insert(String::from("item.heavy_iron_armor"), 1.0);

        let directive = VibeDirective {
            directive_id: 101,
            workspace_id: "skyrim".into(),
            natural_intent:
                "Clear Bleak Falls Barrow, keep health above half, grab alchemy ingredients, don't touch heavy iron armor because my carry weight is trash, whisper-pause for 25 min, then save and close"
                    .into(),
            attached_recording_span: Some((1_200, 1_800)),
            player_report_pin: Some(ObservationPin {
                tick_id: 84_120,
                spatial_roi_norm: Some((0.4, 0.5, 0.2, 0.2)),
                set_of_mark_anchor: Some("[A4]".into()),
                operator_note: "turns too early before sprinting".into(),
            }),
        };

        // Requesting Detent 2 under max_allowed_detent = 0 clamps to Detent 0 automatically!
        let (receipt, pins) =
            exec.load_vibe_directive(&directive, &known_tags, 0, 2, &[frame_ok, frame_bad]);
        assert_eq!(receipt.detent_clamped_from, Some(2));
        assert_eq!(receipt.shadow_frames_tested, 2);
        assert_eq!(receipt.shadow_frames_matched, 1);
        assert!(receipt.stance_line.contains("TON(180ms)"));
        assert!(receipt.inhibit_line.contains("item.heavy_iron_armor"));
        assert!(receipt.stop_line.contains("SaveAndExitToDesktop"));
        // "alchemy ingredients" wasn't in known_tags -> surfaced as a "Show-Me" AmbiguityPin + fourth-wall prompt!
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].unresolved_symbol, "alchemy ingredients");
        assert_eq!(exec.fourth_wall_inbox.len(), 1);

        // Resolving the AmbiguityPin clears pending pins & mid-run refinement updates speed + inhibits.
        let job = exec.active_job_card.as_mut().unwrap();
        let _ = resolve_ambiguity_pin_on_job_card(
            job,
            &mut exec.pending_ambiguity_pins,
            pins[0].pin_id,
            "loot.alchemy_herb",
        )
        .unwrap();
        assert!(exec.pending_ambiguity_pins.is_empty());

        let (refined_receipt, _) = apply_vibe_refinement_delta(
            exec.active_job_card.as_mut().unwrap(),
            "Too timid, push faster and stop checking urn small",
            &known_tags,
        )
        .unwrap();
        assert!(refined_receipt.stance_line.contains("Speed 82%"));
        assert!(refined_receipt.inhibit_line.contains("item.urn_small"));

        // Plane 2 (`DiegeticNpc`): vetoes Crown Shop option and picks single safe quest option;
        // escalates across the fourth wall when an irreversible/costly option is presented.
        let npc_safe = exec.evaluate_npc_dialogue_turn(&NpcDialogueObservation {
            npc_name: "Lucan Valerius".into(),
            utterance_text: "Bring back the Golden Claw.".into(),
            options: alloc::vec![
                NpcDialogueOption {
                    option_index: 0,
                    anchor_id: "[A1]".into(),
                    label_text: "I'll retrieve the claw.".into(),
                    semantic_tag: Some("quest.accept".into()),
                    is_irreversible_or_costly: false,
                },
                NpcDialogueOption {
                    option_index: 1,
                    anchor_id: "[A2]".into(),
                    label_text: "Open Crown Shop".into(),
                    semantic_tag: Some("crown_shop".into()),
                    is_irreversible_or_costly: true,
                },
            ],
        });
        assert!(matches!(
            npc_safe,
            NpcDialogueDecision::SelectOption {
                option_index: 0,
                ..
            }
        ));

        let npc_costly = exec.evaluate_npc_dialogue_turn(&NpcDialogueObservation {
            npc_name: "Jarl Balgruuf".into(),
            utterance_text: "Choose your allegiance.".into(),
            options: alloc::vec![NpcDialogueOption {
                option_index: 0,
                anchor_id: "[A1]".into(),
                label_text: "Pledge 5,000 gold".into(),
                semantic_tag: Some("faction.pledge".into()),
                is_irreversible_or_costly: true,
            }],
        });
        assert!(matches!(
            npc_costly,
            NpcDialogueDecision::EscalateToFourthWall(_)
        ));

        // Plane 3 (`PeerPlayerSocial`): mid-combat whisper defers pause until safe while notifying;
        // GM / bot-check prompt unconditionally latches takeover_latched for human takeover!
        let whisper_combat = exec.evaluate_peer_social_turn(&SocialObservation {
            sender_display_name: "FriendWizard".into(),
            kind: SocialEventKind::DirectWhisper,
            message_text: "want to run Darkmoor next?".into(),
            currently_in_lethal_combat: true,
        });
        assert!(matches!(
            whisper_combat,
            SocialTurnDecision::DeferPauseUntilSafeThenNotify(_)
        ));
        assert!(!exec.frame.takeover_latched);

        let gm_check = exec.evaluate_peer_social_turn(&SocialObservation {
            sender_display_name: "[GM] Moderator".into(),
            kind: SocialEventKind::ModerationOrGmPrompt,
            message_text: "Hello, are you there?".into(),
            currently_in_lethal_combat: false,
        });
        assert!(matches!(
            gm_check,
            SocialTurnDecision::HardPauseForHumanVerification(_)
        ));
        assert!(exec.frame.takeover_latched);
    }

    #[test]
    fn umwelt_vfs_director_cues_epistemic_curiosity_and_rubber_band_tether_hold() {
        let mut exec = HostExecutive::new();
        let _ = exec.sync_target_and_authority("skyrim", "hwnd:99", 1_000, true, true, true, false);

        // 1. Typed `/umwelt` VFS enforces read projections and GuardedMotorSink write ACLs.
        assert!(exec
            .read_umwelt_projection("/umwelt/self/homeostasis")
            .is_ok());
        assert!(exec.read_umwelt_projection("/umwelt/unknown/node").is_err());
        assert!(
            check_umwelt_write_acl("/umwelt/self/vitals", OnboardPermissionMode::Play, true)
                .is_err()
        );
        assert!(
            check_umwelt_write_acl("/umwelt/self/motor", OnboardPermissionMode::Observe, true)
                .is_err()
        );
        assert!(
            check_umwelt_write_acl("/umwelt/self/motor", OnboardPermissionMode::Play, true).is_ok()
        );

        // 2. Risk-adjusted curiosity collapses automatically when propagated hazard spikes!
        let calm_curiosity = compute_curiosity_utility_q16(45_000, 40_000, 30_000, 600, 2_000);
        let lethal_curiosity = compute_curiosity_utility_q16(45_000, 40_000, 30_000, 600, 60_000);
        assert!(calm_curiosity > lethal_curiosity * 3);
        assert!(diagnose_campaign_stagnation(0, -5, 6, 2));

        // 3. Under GuidedNpc, low-hazard side-quest pitches a Glass toast; switching leash via
        //    DirectorCue to TetheredExplorer auto-approves micro-detour and rubber-bands on hazard spike!
        let quest = EpistemicSideQuest {
            quest_id: 7,
            archetype: QuestArchetype::FrontierCartography,
            gm_pitch: "Peek unmapped east catacomb archway (~20s)".into(),
            expected_info_gain_q16: 42_000,
            estimated_hazard_q16: 4_000,
            max_detour_ticks: 1_200,
            max_tether_radius_norm: 16_000,
            resume_policy: DetourResumePolicy::ReturnToBreadcrumb,
        };
        assert_eq!(
            exec.evaluate_epistemic_side_quest(quest.clone(), 55_000),
            SideQuestDisposition::PitchedToastOnGlass
        );
        assert_eq!(exec.pitched_side_quests.len(), 1);

        let _ = exec.apply_director_cue(DirectorCue::SetAutonomyLeash(
            AutonomyTier::TetheredExplorer,
        ));
        assert_eq!(
            exec.evaluate_epistemic_side_quest(quest, 55_000),
            SideQuestDisposition::AutoApprovedMicroDetour
        );
        assert!(exec.active_side_quest.is_some());

        // Unexpected hornets' nest (`observed_hazard_q16 = 45_000`) immediately pops detour & rubber-bands!
        let tether_trip = exec.step_active_detour_tether(120, 45_000, 5_000, false);
        assert_eq!(
            tether_trip,
            Some(SideQuestDisposition::AbortedRubberBandToBreadcrumb)
        );
        assert!(exec.active_side_quest.is_none());
        assert!(!exec.monologue_stream.is_empty());
    }
}
