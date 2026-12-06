#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `fetch_quest_planner`: Offline bounded fetch-quest turn-in/accept planner and
//! `OperationEnvelopeV1<TypedFunctionRequest>` card producer (`PROP-W101-FETCH-QUEST-LOOP-01`,
//! Slice F3).
//!
//! # Component Ownership & Safety Invariants
//! - **Pure Offline Planner (`Facts != Authority != Actions`):** Emits typed semantic
//!   [`OperationEnvelopeV1<TypedFunctionRequest>`] proposals only when explicitly configured in
//!   [`FetchQuestPermission::Play`]. In [`FetchQuestPermission::Observe`] mode, it emits **zero**
//!   actuation envelopes (`physical_dispatch_proposed == false`). It never accesses OS input,
//!   windows, or live game memory.
//! - **Fail-Closed Preconditions on Every Tick:** Requires exact pinned build hash, exact target
//!   PID/HWND identity, fresh non-monotonic-checked objective text, focused window, no user
//!   takeover, non-loading, non-combat, and readable health/mana vitals.
//! - **Postcondition Verification:** Accepting or completing a quest is NEVER marked complete on
//!   proposal emission alone — the planner advances to [`FetchQuestPhase::VerifyJournalAdvance`]
//!   and completes only when a subsequent observation shows a changed objective or completed quest.
//! - **Loop Guard & Dialogue Safety:** Rejects duplicate consecutive dialogue pages, premature or
//!   ambiguous reward screens, exceeded page/step budgets, unmapped targets lacking a fresh visual
//!   arrow, policy-rejected quest offers, and repeated `(quest_title, objective_text, target)`
//!   loops without progress.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.quest.fetch-plan",
        inputs: &["pinned-observation", "permission"],
        outputs: &["operation-envelope"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Context,
            maelstrom_core::data_service::DataTopic::Intent,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::operation_envelope::{
    FactPrecondition, OperationEnvelopeV1, TypedFunctionRequest, OPERATION_ENVELOPE_SCHEMA_V1,
};

use crate::quest_domain::{find_spatial_anchor, SpatialAnchor};
use crate::quest_intent::{
    QuestOfferDecision, VerifiedQuestAllowlist, W101QuestIntent, W101QuestIntentAction,
};

/// Default maximum age (`2,000 ms`) of tracked objective text before failing closed as stale.
pub const DEFAULT_MAX_OBJECTIVE_AGE_MS: u64 = 2_000;

/// Default maximum dialogue pages advanced in one conversation (`12`, matching
/// `W101QuestConversationOperation.cs`).
pub const DEFAULT_MAX_DIALOGUE_PAGES: u32 = 12;

/// Default maximum attempts per phase before failing closed.
pub const DEFAULT_MAX_ATTEMPTS_PER_PHASE: u32 = 3;

/// Default total step budget across one bounded fetch-quest cycle.
pub const DEFAULT_MAX_TOTAL_STEPS: u32 = 32;

/// Default maximum times the same `(quest_title, objective_text, target)` key may start without
/// verified journal progress before tripping the loop guard.
pub const DEFAULT_MAX_REPEAT_SAME_KEY: u32 = 2;

/// Default per-request execution budget (`3,000 ms`) embedded in emitted `TypedFunctionRequest`s.
pub const DEFAULT_REQUEST_BUDGET_MS: u64 = 3_000;

/// Permission boundary orthogonal to resume mode (`Observe` emits zero actuation proposals).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FetchQuestPermission {
    /// Zero-input observation and planning only; emits zero `TypedFunctionRequest` envelopes.
    Observe,
    /// Bounded proposal emission under an external single-owner scheduler/input lease.
    Play,
}

/// Caller-injected configuration and preconditions for [`FetchQuestPlanner`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchQuestPlannerConfig {
    /// Permission mode (`Observe` emits zero proposals; `Play` emits typed envelopes).
    pub permission: FetchQuestPermission,
    /// Exact pinned executable build hash required on every observation.
    pub pinned_build_hash: String,
    /// Exact target process ID required on every observation.
    pub expected_target_pid: u32,
    /// Exact target window handle required on every observation.
    pub expected_target_hwnd: u64,
    /// Correlation ID stamped onto emitted [`OperationEnvelopeV1`] records.
    pub correlation_id: String,
    /// Maximum tolerated age of tracked objective text (`ms`).
    pub max_objective_age_ms: u64,
    /// Maximum dialogue pages allowed in a single conversation (`<= 12` default).
    pub max_dialogue_pages: u32,
    /// Maximum retries for waiting on postcondition verification before halting.
    pub max_attempts_per_phase: u32,
    /// Total planner ticks allowed for one cycle before halting.
    pub max_total_steps: u32,
    /// Maximum repeat starts on the same `(quest_title, objective_text, target)` key.
    pub max_repeat_same_key: u32,
    /// Per-request budget (`ms`) attached to emitted [`TypedFunctionRequest`]s.
    pub request_budget_ms: u64,
    /// Verified allowlist governing quest offers during `PageDialogue`.
    pub allowlist: VerifiedQuestAllowlist,
}

impl FetchQuestPlannerConfig {
    /// Creates an `Observe`-default config pinned to an exact build and target identity.
    #[must_use]
    pub fn observe_pinned(
        pinned_build_hash: impl Into<String>,
        expected_target_pid: u32,
        expected_target_hwnd: u64,
        correlation_id: impl Into<String>,
        allowlist: VerifiedQuestAllowlist,
    ) -> Self {
        Self {
            permission: FetchQuestPermission::Observe,
            pinned_build_hash: pinned_build_hash.into(),
            expected_target_pid,
            expected_target_hwnd,
            correlation_id: correlation_id.into(),
            max_objective_age_ms: DEFAULT_MAX_OBJECTIVE_AGE_MS,
            max_dialogue_pages: DEFAULT_MAX_DIALOGUE_PAGES,
            max_attempts_per_phase: DEFAULT_MAX_ATTEMPTS_PER_PHASE,
            max_total_steps: DEFAULT_MAX_TOTAL_STEPS,
            max_repeat_same_key: DEFAULT_MAX_REPEAT_SAME_KEY,
            request_budget_ms: DEFAULT_REQUEST_BUDGET_MS,
            allowlist,
        }
    }
}

/// Snapshot of read-only observations fed into [`FetchQuestPlanner::step`] on each tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FetchQuestObservation {
    /// Caller-supplied monotonic clock timestamp (`ms`).
    pub now_ms: u64,
    /// Observed client executable build hash.
    pub build_hash: String,
    /// Observed target process ID (`None` if unattached).
    pub target_pid: Option<u32>,
    /// Observed target window handle (`None` if unattached).
    pub target_hwnd: Option<u64>,
    /// True when the target window holds foreground focus.
    pub window_focused: bool,
    /// True when user mouse/keyboard takeover is active.
    pub user_takeover_active: bool,
    /// Tri-state loading flag (`Some(false)` required to proceed).
    pub loading: Option<bool>,
    /// Tri-state combat flag (`Some(false)` required to proceed).
    pub in_combat: Option<bool>,
    /// Observed health ratio (`Some(_)` required; `None` fails closed).
    pub health_ratio: Option<f64>,
    /// Observed mana ratio (`Some(_)` required; `None` fails closed).
    pub mana_ratio: Option<f64>,
    /// Current tracked quest title (if visible).
    pub quest_title: Option<String>,
    /// Optional stable quest identifier (from journal/memory/pack) used to distinguish
    /// independent quests that share a display title or objective text.
    #[serde(default)]
    pub quest_id: Option<String>,
    /// Optional stable quest stage/step identifier used to distinguish consecutive stages
    /// within the same quest that share identical objective text.
    #[serde(default)]
    pub stage_id: Option<String>,
    /// Whether the active/offered quest is mainline (`None` if unknown).
    pub is_mainline: Option<bool>,
    /// Current tracked objective text (if visible).
    pub objective_text: Option<String>,
    /// Capture timestamp (`ms`) when `objective_text` was observed.
    pub objective_observed_ms: u64,
    /// True when the tracked quest is independently observed as completed/turned in.
    pub quest_completed: bool,
    /// Optional fresh visual quest arrow angle (`radians`, clockwise from up).
    pub fresh_arrow_screen_rad: Option<f64>,
    /// True when destination arrival has been independently verified.
    pub arrived_at_target: bool,
    /// Active interaction prompt text (`"Press X to Talk"`), if visible.
    pub interaction_prompt: Option<String>,
    /// True when an NPC dialogue pane is currently open.
    pub dialogue_open: bool,
    /// Current dialogue page text, if `dialogue_open`.
    pub dialogue_text: Option<String>,
    /// True when the current dialogue page is the final accept/turn-in page.
    pub dialogue_is_final: bool,
    /// True when the quest turn-in reward banner/screen is visible.
    pub reward_screen_visible: bool,
    /// Optional offered quest's initial objective (for fetch-compatibility policy checks).
    pub offered_initial_objective: Option<String>,
}

/// Current lifecycle phase of [`FetchQuestPlanner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FetchQuestPhase {
    /// Parsing tracked objective and resolving anchor or arrow guidance.
    ResolveObjective,
    /// Navigating toward the resolved anchor or visual arrow.
    NavigateToTarget,
    /// Interacting with an observed prompt (`Press X`).
    InteractPrompt,
    /// Advancing dialogue pages until final offer or turn-in screen.
    PageDialogue,
    /// Waiting for independent journal change or completion after Accept/Complete.
    VerifyJournalAdvance,
    /// Cycle reached verified completion (arrival for `Go To`, or journal advance).
    Completed,
    /// Cycle halted fail-closed on a safety, budget, policy, or anomaly boundary.
    Halted,
}

/// Machine-readable fail-closed halt reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FetchQuestStopReason {
    /// Pinned build hash, target PID, or target HWND did not match config.
    TargetIdentityMismatch,
    /// Target window lost focus.
    FocusLost,
    /// Human takeover is active.
    UserTakeover,
    /// Client is loading or loading state is unknown (`None`).
    LoadingOrUnknownLoading,
    /// Client is in combat or combat state is unknown (`None`).
    CombatOrUnknownCombat,
    /// Health or mana ratio is unreadable (`None`).
    UnreadVitals,
    /// Objective text is missing, stale, or non-monotonic relative to `now_ms`.
    StaleOrMissingObjective,
    /// Objective text failed `W101QuestIntent::parse` or is outside fetch-quest scope.
    UnsupportedObjective {
        /// Parser reason code or action name.
        detail: String,
    },
    /// Target is not in `quest_domain` anchors AND no fresh visual arrow is available.
    UnmappedTargetWithoutArrow {
        /// Unmapped target name.
        target: String,
    },
    /// Consecutive dialogue advance saw identical page text (stalled/stuck dialogue).
    DuplicateDialoguePage,
    /// Reward screen appeared before final turn-in page or while expecting a non-reward advance.
    PrematureOrAmbiguousReward,
    /// Dialogue page cap (`max_dialogue_pages`) was exceeded.
    DialoguePageBudgetExceeded,
    /// Quest offer was declined or withheld by [`VerifiedQuestAllowlist`].
    OfferRejectedByPolicy {
        /// Allowlist decision reason.
        reason: String,
    },
    /// Journal objective did not change after Accept/Complete within retry budget.
    JournalDidNotAdvance,
    /// Observed journal/tracker switched to an unrelated quest title; its objective change or
    /// completion must never be attributed to the active fetch-quest cycle.
    TrackedQuestMismatch {
        /// Active quest title bound at cycle start.
        expected: String,
        /// Unrelated quest title observed in the journal/tracker.
        observed: String,
    },
    /// Same `(quest_title, objective_text, target)` repeated past `max_repeat_same_key`.
    LoopGuardTripped,
    /// Total step budget (`max_total_steps`) exhausted.
    StepBudgetExhausted,
}

/// Resolved target guidance chosen for navigation (anchor preferred, fresh arrow fallback).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ResolvedFetchGuidance {
    /// Static `quest_domain` spatial anchor matched by target name.
    Anchor {
        /// Anchor display name.
        name: String,
        /// Canonical zone identifier.
        zone: String,
        /// Target coordinates `[x, y, z]`.
        xyz: [f64; 3],
    },
    /// Visual arrow screen angle candidate (no static anchor found).
    VisualArrowCandidate {
        /// Screen-space angle in radians (clockwise from up; NOT a world bearing).
        screen_radians: f64,
    },
}

/// Receipt emitted once a bounded fetch-quest cycle reaches verified completion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchQuestCompletionReceipt {
    /// Quest title at cycle start.
    pub quest_title: String,
    /// Stable quest identifier at cycle start, when supplied.
    #[serde(default)]
    pub quest_id: Option<String>,
    /// Stable quest stage identifier at cycle start, when supplied.
    #[serde(default)]
    pub previous_stage_id: Option<String>,
    /// Independently observed quest stage identifier after cycle, when supplied.
    #[serde(default)]
    pub next_stage_id: Option<String>,
    /// Objective text at cycle start.
    pub previous_objective: String,
    /// Independently observed objective text after cycle (or `None` when `quest_completed`).
    pub next_objective: Option<String>,
    /// True when journal objective change or completion was verified (or arrival for `Go To`).
    pub verified_postcondition: bool,
    /// Number of dialogue pages advanced during this cycle.
    pub dialogue_pages_advanced: u32,
    /// Total planner ticks consumed.
    pub total_steps: u32,
}

/// Output of a single [`FetchQuestPlanner::step`] evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FetchQuestStepDecision {
    /// `Observe` mode: planned phase recorded with **zero** physical dispatch proposals.
    ObserveOnly {
        /// Current planner phase.
        phase: FetchQuestPhase,
        /// Resolved guidance if available.
        guidance: Option<ResolvedFetchGuidance>,
        /// Always `false` in `ObserveOnly`.
        physical_dispatch_proposed: bool,
    },
    /// `Play` mode: emitted one validated [`OperationEnvelopeV1<TypedFunctionRequest>`] for the
    /// external single-owner scheduler/input lease.
    ProposeEnvelope {
        /// Planner phase emitting this envelope.
        phase: FetchQuestPhase,
        /// Envelope carrying semantic intent, idempotency key, preconditions, and postcondition.
        envelope: OperationEnvelopeV1<TypedFunctionRequest>,
        /// Resolved guidance if available.
        guidance: Option<ResolvedFetchGuidance>,
    },
    /// Planner is waiting for postcondition observation (no duplicate dispatch emitted).
    AwaitVerification {
        /// Current planner phase.
        phase: FetchQuestPhase,
        /// Remaining verification ticks before halting.
        attempts_remaining: u32,
    },
    /// Cycle reached verified completion.
    Completed(FetchQuestCompletionReceipt),
    /// Cycle halted fail-closed with an explicit stop reason.
    Halted(FetchQuestStopReason),
}

/// Bounded, pure-state offline fetch-quest planner (`PROP-W101-FETCH-QUEST-LOOP-01`, Slice F3).
#[derive(Debug, Clone)]
pub struct FetchQuestPlanner {
    config: FetchQuestPlannerConfig,
    phase: FetchQuestPhase,
    total_steps: u32,
    envelope_seq: u64,
    dialogue_pages_advanced: u32,
    verify_attempts: u32,
    active_quest_title: Option<String>,
    active_quest_id: Option<String>,
    baseline_stage_id: Option<String>,
    baseline_objective: Option<String>,
    active_intent: Option<W101QuestIntent>,
    active_guidance: Option<ResolvedFetchGuidance>,
    last_dialogue_text: Option<String>,
    last_stop_reason: Option<FetchQuestStopReason>,
    loop_guard_counts: BTreeMap<(String, String, String, String), u32>,
}

impl FetchQuestPlanner {
    /// Creates a new planner initialized at [`FetchQuestPhase::ResolveObjective`].
    #[must_use]
    pub fn new(config: FetchQuestPlannerConfig) -> Self {
        Self {
            config,
            phase: FetchQuestPhase::ResolveObjective,
            total_steps: 0,
            envelope_seq: 0,
            dialogue_pages_advanced: 0,
            verify_attempts: 0,
            active_quest_title: None,
            active_quest_id: None,
            baseline_stage_id: None,
            baseline_objective: None,
            active_intent: None,
            active_guidance: None,
            last_dialogue_text: None,
            last_stop_reason: None,
            loop_guard_counts: BTreeMap::new(),
        }
    }

    /// Returns the current lifecycle phase.
    #[must_use]
    pub const fn phase(&self) -> FetchQuestPhase {
        self.phase
    }

    /// Returns the total planner ticks consumed in the current cycle.
    #[must_use]
    pub const fn total_steps(&self) -> u32 {
        self.total_steps
    }

    /// Returns the configured maximum total ticks allowed for one cycle.
    #[must_use]
    pub const fn max_total_steps(&self) -> u32 {
        self.config.max_total_steps
    }

    /// Returns the number of dialogue pages advanced in the current cycle.
    #[must_use]
    pub const fn dialogue_pages_advanced(&self) -> u32 {
        self.dialogue_pages_advanced
    }

    /// Returns the immutable configuration bound to this planner session.
    #[must_use]
    pub const fn config(&self) -> &FetchQuestPlannerConfig {
        &self.config
    }

    /// Resets per-cycle state for the next objective while preserving `loop_guard_counts` so
    /// repeated stuck objectives still trip the loop guard across cycles.
    pub fn reset_for_next_objective(&mut self) {
        self.phase = FetchQuestPhase::ResolveObjective;
        self.total_steps = 0;
        self.dialogue_pages_advanced = 0;
        self.verify_attempts = 0;
        self.active_quest_title = None;
        self.active_quest_id = None;
        self.baseline_stage_id = None;
        self.baseline_objective = None;
        self.active_intent = None;
        self.active_guidance = None;
        self.last_dialogue_text = None;
        self.last_stop_reason = None;
    }

    fn halt(&mut self, reason: FetchQuestStopReason) -> FetchQuestStepDecision {
        self.phase = FetchQuestPhase::Halted;
        self.last_stop_reason = Some(reason.clone());
        FetchQuestStepDecision::Halted(reason)
    }

    /// Evaluates one observation tick and returns a fail-closed [`FetchQuestStepDecision`].
    pub fn step(&mut self, obs: &FetchQuestObservation) -> FetchQuestStepDecision {
        // Once halted, keep returning the original stop reason until the caller explicitly resets
        // the cycle or session (never mask the original halt as StepBudgetExhausted).
        if self.phase == FetchQuestPhase::Halted {
            return FetchQuestStepDecision::Halted(
                self.last_stop_reason
                    .clone()
                    .unwrap_or(FetchQuestStopReason::StepBudgetExhausted),
            );
        }

        if let Some(reason) = self.check_safety_preconditions(obs) {
            return self.halt(reason);
        }

        if self.total_steps >= self.config.max_total_steps {
            return self.halt(FetchQuestStopReason::StepBudgetExhausted);
        }
        self.total_steps = self.total_steps.saturating_add(1);

        // VerifyJournalAdvance does not require the old objective to still be active (the quest
        // may have just completed or transitioned to a new objective!).
        if self.phase == FetchQuestPhase::VerifyJournalAdvance {
            return self.step_verify_journal_advance(obs);
        }

        // All active phases before verification require a fresh tracked objective.
        if let Some(reason) = self.check_objective_freshness(obs) {
            return self.halt(reason);
        }

        // Once bound to a quest title, reject switching to an unrelated tracked quest in any
        // active phase so another quest's state cannot hijack navigation, dialogue, or arrival.
        if self.phase != FetchQuestPhase::ResolveObjective {
            if let Some(reason) = self.check_tracked_quest_mismatch(obs) {
                return self.halt(reason);
            }
        }

        match self.phase {
            FetchQuestPhase::ResolveObjective => self.step_resolve_objective(obs),
            FetchQuestPhase::NavigateToTarget => self.step_navigate(obs),
            FetchQuestPhase::InteractPrompt => self.step_interact(obs),
            FetchQuestPhase::PageDialogue => self.step_page_dialogue(obs),
            FetchQuestPhase::VerifyJournalAdvance => self.step_verify_journal_advance(obs),
            FetchQuestPhase::Completed => FetchQuestStepDecision::Completed(
                self.build_completion_receipt(obs.objective_text.clone(), obs.stage_id.clone()),
            ),
            FetchQuestPhase::Halted => FetchQuestStepDecision::Halted(
                self.last_stop_reason
                    .clone()
                    .unwrap_or(FetchQuestStopReason::StepBudgetExhausted),
            ),
        }
    }

    fn check_safety_preconditions(
        &self,
        obs: &FetchQuestObservation,
    ) -> Option<FetchQuestStopReason> {
        if self.config.pinned_build_hash.trim().is_empty()
            || !obs
                .build_hash
                .eq_ignore_ascii_case(self.config.pinned_build_hash.trim())
            || obs.target_pid != Some(self.config.expected_target_pid)
            || obs.target_hwnd != Some(self.config.expected_target_hwnd)
        {
            return Some(FetchQuestStopReason::TargetIdentityMismatch);
        }
        if obs.user_takeover_active {
            return Some(FetchQuestStopReason::UserTakeover);
        }
        if !obs.window_focused {
            return Some(FetchQuestStopReason::FocusLost);
        }
        if obs.loading != Some(false) {
            return Some(FetchQuestStopReason::LoadingOrUnknownLoading);
        }
        if obs.in_combat != Some(false) {
            return Some(FetchQuestStopReason::CombatOrUnknownCombat);
        }
        let vitals_ok = obs.health_ratio.is_some_and(|v| v.is_finite())
            && obs.mana_ratio.is_some_and(|v| v.is_finite());
        if !vitals_ok {
            return Some(FetchQuestStopReason::UnreadVitals);
        }
        None
    }

    fn check_objective_freshness(
        &self,
        obs: &FetchQuestObservation,
    ) -> Option<FetchQuestStopReason> {
        let has_obj = obs
            .objective_text
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        if !has_obj || obs.objective_observed_ms == 0 || obs.now_ms < obs.objective_observed_ms {
            return Some(FetchQuestStopReason::StaleOrMissingObjective);
        }
        if obs.now_ms.saturating_sub(obs.objective_observed_ms) > self.config.max_objective_age_ms {
            return Some(FetchQuestStopReason::StaleOrMissingObjective);
        }
        None
    }

    fn step_resolve_objective(&mut self, obs: &FetchQuestObservation) -> FetchQuestStepDecision {
        let obj_text = obs.objective_text.as_deref().unwrap_or("").trim();
        let intent = W101QuestIntent::parse(obj_text);
        let fetch_supported = matches!(
            intent.action,
            W101QuestIntentAction::Talk
                | W101QuestIntentAction::Destination
                | W101QuestIntentAction::Explore
                | W101QuestIntentAction::Collect
                | W101QuestIntentAction::UseObject
        );
        if !fetch_supported {
            return self.halt(FetchQuestStopReason::UnsupportedObjective {
                detail: intent
                    .unsupported_reason
                    .unwrap_or_else(|| format!("{:?}", intent.action)),
            });
        }

        let target_name = intent.target.clone().unwrap_or_default();
        let guidance = if let Some(anchor) = find_spatial_anchor(&target_name) {
            anchor_to_guidance(anchor)
        } else if let Some(rad) = obs
            .fresh_arrow_screen_rad
            .filter(|r| r.is_finite() && r.abs() <= core::f64::consts::PI)
        {
            ResolvedFetchGuidance::VisualArrowCandidate {
                screen_radians: rad,
            }
        } else {
            return self.halt(FetchQuestStopReason::UnmappedTargetWithoutArrow {
                target: target_name,
            });
        };

        let title = obs.quest_title.as_deref().unwrap_or("").trim().to_string();
        let quest_id = obs
            .quest_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let stage_id = obs
            .stage_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let identity_key = quest_id.clone().unwrap_or_else(|| title.clone());
        let stage_key = stage_id.clone().unwrap_or_default();
        let loop_key = (identity_key, stage_key, obj_text.to_string(), target_name);
        let count = self.loop_guard_counts.entry(loop_key).or_insert(0);
        *count = count.saturating_add(1);
        if *count > self.config.max_repeat_same_key {
            return self.halt(FetchQuestStopReason::LoopGuardTripped);
        }

        self.active_quest_title = Some(title);
        self.active_quest_id = quest_id;
        self.baseline_stage_id = stage_id;
        self.baseline_objective = Some(obj_text.to_string());
        self.active_intent = Some(intent);
        self.active_guidance = Some(guidance);
        self.phase = FetchQuestPhase::NavigateToTarget;

        self.step_navigate(obs)
    }

    fn step_navigate(&mut self, obs: &FetchQuestObservation) -> FetchQuestStepDecision {
        // If this is a `Go To` (`arrival_only`) objective and arrival is already verified, stop
        // cleanly without interacting or opening dialogue.
        let arrival_only = self
            .active_intent
            .as_ref()
            .is_some_and(|i| i.arrival_only());
        if arrival_only && obs.arrived_at_target {
            self.phase = FetchQuestPhase::Completed;
            return FetchQuestStepDecision::Completed(
                self.build_completion_receipt(obs.objective_text.clone(), obs.stage_id.clone()),
            );
        }

        if !arrival_only
            && obs
                .interaction_prompt
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty())
        {
            self.phase = FetchQuestPhase::InteractPrompt;
            return self.step_interact(obs);
        }

        if obs.dialogue_open {
            self.phase = FetchQuestPhase::PageDialogue;
            return self.step_page_dialogue(obs);
        }

        if self.config.permission == FetchQuestPermission::Observe {
            return FetchQuestStepDecision::ObserveOnly {
                phase: self.phase,
                guidance: self.active_guidance.clone(),
                physical_dispatch_proposed: false,
            };
        }

        let mut params = BTreeMap::new();
        let intent_name = match &self.active_guidance {
            Some(ResolvedFetchGuidance::Anchor { name, zone, xyz }) => {
                params.insert("anchor_name".to_string(), name.clone());
                params.insert("zone".to_string(), zone.clone());
                params.insert(
                    "xyz".to_string(),
                    format!("{:.2},{:.2},{:.2}", xyz[0], xyz[1], xyz[2]),
                );
                "NavigateToAnchor"
            }
            Some(ResolvedFetchGuidance::VisualArrowCandidate { screen_radians }) => {
                params.insert(
                    "arrow_screen_rad".to_string(),
                    format!("{screen_radians:.4}"),
                );
                "FollowQuestArrow"
            }
            None => {
                return self.halt(FetchQuestStopReason::UnmappedTargetWithoutArrow {
                    target: String::new(),
                });
            }
        };

        let postcondition = if arrival_only {
            FactPrecondition::TextContains {
                fact_id: "navigation.arrival_status".to_string(),
                needle: "arrived".to_string(),
            }
        } else {
            FactPrecondition::TextContains {
                fact_id: "ui.interaction_prompt".to_string(),
                needle: "X".to_string(),
            }
        };
        let envelope = self.build_envelope(intent_name, params, postcondition);
        FetchQuestStepDecision::ProposeEnvelope {
            phase: self.phase,
            envelope,
            guidance: self.active_guidance.clone(),
        }
    }

    fn step_interact(&mut self, obs: &FetchQuestObservation) -> FetchQuestStepDecision {
        if obs.dialogue_open {
            self.phase = FetchQuestPhase::PageDialogue;
            return self.step_page_dialogue(obs);
        }
        let Some(prompt) = obs
            .interaction_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            self.phase = FetchQuestPhase::NavigateToTarget;
            return self.step_navigate(obs);
        };

        if self.config.permission == FetchQuestPermission::Observe {
            return FetchQuestStepDecision::ObserveOnly {
                phase: self.phase,
                guidance: self.active_guidance.clone(),
                physical_dispatch_proposed: false,
            };
        }

        let mut params = BTreeMap::new();
        params.insert("prompt_text".to_string(), prompt.to_string());
        let envelope = self.build_envelope(
            "Interact",
            params,
            FactPrecondition::TextContains {
                fact_id: "ui.dialogue_state".to_string(),
                needle: "open".to_string(),
            },
        );
        FetchQuestStepDecision::ProposeEnvelope {
            phase: self.phase,
            envelope,
            guidance: self.active_guidance.clone(),
        }
    }

    fn step_page_dialogue(&mut self, obs: &FetchQuestObservation) -> FetchQuestStepDecision {
        if !obs.dialogue_open {
            // Dialogue closed without explicit accept/turn-in; check whether journal changed.
            self.phase = FetchQuestPhase::VerifyJournalAdvance;
            return self.step_verify_journal_advance(obs);
        }

        // Premature or ambiguous reward screen: never press Space blindly on a reward screen!
        if obs.reward_screen_visible && !obs.dialogue_is_final {
            return self.halt(FetchQuestStopReason::PrematureOrAmbiguousReward);
        }

        if obs.dialogue_is_final {
            if obs.reward_screen_visible {
                if self.config.permission == FetchQuestPermission::Observe {
                    return FetchQuestStepDecision::ObserveOnly {
                        phase: self.phase,
                        guidance: self.active_guidance.clone(),
                        physical_dispatch_proposed: false,
                    };
                }
                self.phase = FetchQuestPhase::VerifyJournalAdvance;
                self.verify_attempts = 0;
                let envelope = self.build_envelope(
                    "CompleteQuestTurnIn",
                    BTreeMap::new(),
                    FactPrecondition::TextContains {
                        fact_id: "quest.journal_status".to_string(),
                        needle: "advanced".to_string(),
                    },
                );
                return FetchQuestStepDecision::ProposeEnvelope {
                    phase: FetchQuestPhase::PageDialogue,
                    envelope,
                    guidance: self.active_guidance.clone(),
                };
            }

            // Quest offer page: gate strictly through caller-supplied VerifiedQuestAllowlist.
            let offer_title = obs
                .quest_title
                .as_deref()
                .or(self.active_quest_title.as_deref())
                .unwrap_or("");
            match self.config.allowlist.evaluate_offer(
                offer_title,
                obs.is_mainline,
                obs.offered_initial_objective.as_deref(),
            ) {
                QuestOfferDecision::Accept => {
                    if self.config.permission == FetchQuestPermission::Observe {
                        return FetchQuestStepDecision::ObserveOnly {
                            phase: self.phase,
                            guidance: self.active_guidance.clone(),
                            physical_dispatch_proposed: false,
                        };
                    }
                    self.phase = FetchQuestPhase::VerifyJournalAdvance;
                    self.verify_attempts = 0;
                    let mut params = BTreeMap::new();
                    params.insert("quest_title".to_string(), offer_title.to_string());
                    let envelope = self.build_envelope(
                        "AcceptQuestOffer",
                        params,
                        FactPrecondition::TextContains {
                            fact_id: "quest.journal_status".to_string(),
                            needle: "accepted".to_string(),
                        },
                    );
                    return FetchQuestStepDecision::ProposeEnvelope {
                        phase: FetchQuestPhase::PageDialogue,
                        envelope,
                        guidance: self.active_guidance.clone(),
                    };
                }
                QuestOfferDecision::Decline { reason }
                | QuestOfferDecision::WithholdUnknown { reason } => {
                    return self.halt(FetchQuestStopReason::OfferRejectedByPolicy { reason });
                }
            }
        }

        // Non-final dialogue page: check duplicate page and page cap before advancing.
        let page_text = obs.dialogue_text.as_deref().unwrap_or("").trim();
        if let Some(prev) = self.last_dialogue_text.as_deref() {
            if !page_text.is_empty() && prev == page_text {
                return self.halt(FetchQuestStopReason::DuplicateDialoguePage);
            }
        }
        if self.dialogue_pages_advanced >= self.config.max_dialogue_pages {
            return self.halt(FetchQuestStopReason::DialoguePageBudgetExceeded);
        }

        self.last_dialogue_text = Some(page_text.to_string());
        self.dialogue_pages_advanced = self.dialogue_pages_advanced.saturating_add(1);

        if self.config.permission == FetchQuestPermission::Observe {
            return FetchQuestStepDecision::ObserveOnly {
                phase: self.phase,
                guidance: self.active_guidance.clone(),
                physical_dispatch_proposed: false,
            };
        }

        let mut params = BTreeMap::new();
        params.insert(
            "page_index".to_string(),
            self.dialogue_pages_advanced.to_string(),
        );
        let envelope = self.build_envelope(
            "AdvanceDialoguePage",
            params,
            FactPrecondition::TextContains {
                fact_id: "ui.dialogue_page_changed".to_string(),
                needle: "true".to_string(),
            },
        );
        FetchQuestStepDecision::ProposeEnvelope {
            phase: self.phase,
            envelope,
            guidance: self.active_guidance.clone(),
        }
    }

    fn check_tracked_quest_mismatch(
        &self,
        obs: &FetchQuestObservation,
    ) -> Option<FetchQuestStopReason> {
        let expected_id = self.active_quest_id.as_deref().map(str::trim).unwrap_or("");
        let observed_id = obs.quest_id.as_deref().map(str::trim).unwrap_or("");
        if !observed_id.is_empty() && !observed_id.eq_ignore_ascii_case(expected_id) {
            return Some(FetchQuestStopReason::TrackedQuestMismatch {
                expected: expected_id.to_string(),
                observed: observed_id.to_string(),
            });
        }
        let expected_title = self
            .active_quest_title
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        let observed_title = obs.quest_title.as_deref().map(str::trim).unwrap_or("");
        if !observed_title.is_empty() && !observed_title.eq_ignore_ascii_case(expected_title) {
            return Some(FetchQuestStopReason::TrackedQuestMismatch {
                expected: expected_title.to_string(),
                observed: observed_title.to_string(),
            });
        }
        None
    }

    fn step_verify_journal_advance(
        &mut self,
        obs: &FetchQuestObservation,
    ) -> FetchQuestStepDecision {
        // An observation explicitly naming a different quest ID or title must NEVER count as
        // advancement or completion for the active cycle — even when titles or objectives collide.
        if let Some(reason) = self.check_tracked_quest_mismatch(obs) {
            return self.halt(reason);
        }

        let expected_id = self.active_quest_id.as_deref().map(str::trim).unwrap_or("");
        let observed_id = obs.quest_id.as_deref().map(str::trim).unwrap_or("");
        let expected_title = self
            .active_quest_title
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        let observed_title = obs.quest_title.as_deref().map(str::trim).unwrap_or("");
        let baseline = self.baseline_objective.as_deref().unwrap_or("");
        let current = obs.objective_text.as_deref().map(str::trim).unwrap_or("");
        let baseline_stage = self
            .baseline_stage_id
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        let current_stage = obs.stage_id.as_deref().map(str::trim).unwrap_or("");

        let id_matches_for_advance = expected_id.is_empty()
            || (!observed_id.is_empty() && observed_id.eq_ignore_ascii_case(expected_id));
        let title_matches_for_advance = expected_title.is_empty()
            || (!observed_title.is_empty() && observed_title.eq_ignore_ascii_case(expected_title));
        let identity_matches = id_matches_for_advance && title_matches_for_advance;
        let objective_fresh = obs.objective_observed_ms > 0
            && obs.now_ms >= obs.objective_observed_ms
            && obs.now_ms.saturating_sub(obs.objective_observed_ms)
                <= self.config.max_objective_age_ms;
        let objective_changed =
            identity_matches && objective_fresh && !current.is_empty() && current != baseline;
        let stage_advanced = identity_matches
            && objective_fresh
            && !baseline_stage.is_empty()
            && !current_stage.is_empty()
            && !current_stage.eq_ignore_ascii_case(baseline_stage);

        // A completion flag is a claim like any other: it must name this quest and be fresh.
        let completed = identity_matches && objective_fresh && obs.quest_completed;

        if completed || objective_changed || stage_advanced {
            self.phase = FetchQuestPhase::Completed;
            return FetchQuestStepDecision::Completed(self.build_completion_receipt(
                if obs.quest_completed {
                    None
                } else if !current.is_empty() {
                    Some(current.to_string())
                } else {
                    None
                },
                if obs.quest_completed || current_stage.is_empty() {
                    None
                } else {
                    Some(current_stage.to_string())
                },
            ));
        }

        self.verify_attempts = self.verify_attempts.saturating_add(1);
        if self.verify_attempts >= self.config.max_attempts_per_phase {
            return self.halt(FetchQuestStopReason::JournalDidNotAdvance);
        }
        FetchQuestStepDecision::AwaitVerification {
            phase: self.phase,
            attempts_remaining: self
                .config
                .max_attempts_per_phase
                .saturating_sub(self.verify_attempts),
        }
    }

    fn build_envelope(
        &mut self,
        intent: &str,
        params: BTreeMap<String, String>,
        postcondition: FactPrecondition,
    ) -> OperationEnvelopeV1<TypedFunctionRequest> {
        self.envelope_seq = self.envelope_seq.saturating_add(1);
        OperationEnvelopeV1 {
            schema_version: OPERATION_ENVELOPE_SCHEMA_V1,
            correlation_id: self.config.correlation_id.clone(),
            causation_id: self.baseline_objective.clone(),
            idempotency_key: format!(
                "{}:fetch:{}:{}",
                self.config.correlation_id, intent, self.envelope_seq
            ),
            deprecation: None,
            payload: TypedFunctionRequest {
                intent: intent.to_string(),
                params,
                preconditions: vec![
                    FactPrecondition::RatioAtLeast {
                        fact_id: "vital.health_ratio".to_string(),
                        min: 0.01,
                    },
                    // Require an actively observed finite mana reading (>= 0.0) at execution time:
                    // losing the mana observation fails closed (`missing ratio fact 'vital.mana_ratio'`),
                    // while legitimately zero mana still permits non-combat quest navigation/turn-in.
                    FactPrecondition::RatioAtLeast {
                        fact_id: "vital.mana_ratio".to_string(),
                        min: 0.0,
                    },
                ],
                postcondition,
                budget_ms: self.config.request_budget_ms.max(1),
            },
        }
    }

    fn build_completion_receipt(
        &self,
        next_objective: Option<String>,
        next_stage_id: Option<String>,
    ) -> FetchQuestCompletionReceipt {
        FetchQuestCompletionReceipt {
            quest_title: self.active_quest_title.clone().unwrap_or_default(),
            quest_id: self.active_quest_id.clone(),
            previous_stage_id: self.baseline_stage_id.clone(),
            next_stage_id,
            previous_objective: self.baseline_objective.clone().unwrap_or_default(),
            next_objective,
            verified_postcondition: true,
            dialogue_pages_advanced: self.dialogue_pages_advanced,
            total_steps: self.total_steps,
        }
    }
}

fn anchor_to_guidance(anchor: &SpatialAnchor) -> ResolvedFetchGuidance {
    ResolvedFetchGuidance::Anchor {
        name: anchor.name.to_string(),
        zone: anchor.zone.to_string(),
        xyz: [anchor.x, anchor.y, anchor.z],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_config(permission: FetchQuestPermission) -> FetchQuestPlannerConfig {
        let mut cfg = FetchQuestPlannerConfig::observe_pinned(
            "12fe6958",
            59852,
            1_888_684_710,
            "corr-fetch-01",
            VerifiedQuestAllowlist::mainline_and_titles(["The Lore of Magic"]),
        );
        cfg.permission = permission;
        cfg
    }

    fn base_obs(now_ms: u64) -> FetchQuestObservation {
        FetchQuestObservation {
            now_ms,
            build_hash: "12fe6958".to_string(),
            target_pid: Some(59852),
            target_hwnd: Some(1_888_684_710),
            window_focused: true,
            user_takeover_active: false,
            loading: Some(false),
            in_combat: Some(false),
            health_ratio: Some(0.95),
            mana_ratio: Some(0.90),
            quest_title: Some("The Lore of Magic".to_string()),
            quest_id: None,
            stage_id: None,
            is_mainline: Some(true),
            objective_text: Some("Talk To Merle Ambrose in The Commons".to_string()),
            objective_observed_ms: now_ms.saturating_sub(100),
            quest_completed: false,
            fresh_arrow_screen_rad: None,
            arrived_at_target: false,
            interaction_prompt: None,
            dialogue_open: false,
            dialogue_text: None,
            dialogue_is_final: false,
            reward_screen_visible: false,
            offered_initial_objective: None,
        }
    }

    #[test]
    fn positive_fetch_turnin_trace_reaches_verified_journal_advance() {
        let mut planner = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));

        // 1. Resolve Merle Ambrose anchor and emit NavigateToAnchor envelope.
        let s1 = planner.step(&base_obs(1_000));
        match s1 {
            FetchQuestStepDecision::ProposeEnvelope {
                phase,
                envelope,
                guidance,
            } => {
                assert_eq!(phase, FetchQuestPhase::NavigateToTarget);
                assert!(envelope.validate_envelope().is_ok());
                assert!(envelope.payload.validate().is_ok());
                assert_eq!(envelope.payload.intent, "NavigateToAnchor");
                assert!(matches!(
                    guidance,
                    Some(ResolvedFetchGuidance::Anchor { .. })
                ));
            }
            other => panic!("expected NavigateToAnchor proposal, got {other:?}"),
        }

        // 2. Prompt visible -> Interact envelope.
        let mut obs2 = base_obs(1_500);
        obs2.interaction_prompt = Some("Press X to Talk".to_string());
        let s2 = planner.step(&obs2);
        assert!(matches!(
            s2,
            FetchQuestStepDecision::ProposeEnvelope {
                phase: FetchQuestPhase::InteractPrompt,
                ..
            }
        ));

        // 3. Dialogue page 1 & page 2 (distinct text) -> AdvanceDialoguePage.
        let mut obs3 = base_obs(2_000);
        obs3.dialogue_open = true;
        obs3.dialogue_text = Some("Welcome back, young Wizard!".to_string());
        let s3 = planner.step(&obs3);
        assert!(matches!(
            s3,
            FetchQuestStepDecision::ProposeEnvelope {
                phase: FetchQuestPhase::PageDialogue,
                ..
            }
        ));

        let mut obs4 = base_obs(2_500);
        obs4.dialogue_open = true;
        obs4.dialogue_text = Some("You have done well in Wizard City.".to_string());
        let s4 = planner.step(&obs4);
        assert!(matches!(
            s4,
            FetchQuestStepDecision::ProposeEnvelope {
                phase: FetchQuestPhase::PageDialogue,
                ..
            }
        ));

        // 4. Final reward screen -> CompleteQuestTurnIn envelope; still not marked Completed!
        let mut obs5 = base_obs(3_000);
        obs5.dialogue_open = true;
        obs5.dialogue_is_final = true;
        obs5.reward_screen_visible = true;
        let s5 = planner.step(&obs5);
        match s5 {
            FetchQuestStepDecision::ProposeEnvelope { envelope, .. } => {
                assert_eq!(envelope.payload.intent, "CompleteQuestTurnIn");
            }
            other => panic!("expected CompleteQuestTurnIn, got {other:?}"),
        }
        assert_eq!(planner.phase(), FetchQuestPhase::VerifyJournalAdvance);

        // 5. Next observation confirms new journal objective -> Completed!
        let mut obs6 = base_obs(3_500);
        obs6.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        let s6 = planner.step(&obs6);
        match s6 {
            FetchQuestStepDecision::Completed(receipt) => {
                assert!(receipt.verified_postcondition);
                assert_eq!(
                    receipt.next_objective.as_deref(),
                    Some("Talk To Bartleby in Ravenwood")
                );
                assert_eq!(receipt.dialogue_pages_advanced, 2);
            }
            other => panic!("expected Completed receipt, got {other:?}"),
        }
    }

    #[test]
    fn observe_mode_emits_zero_physical_dispatch_envelopes() {
        let mut planner = FetchQuestPlanner::new(base_config(FetchQuestPermission::Observe));
        let trace = [
            base_obs(1_000),
            {
                let mut o = base_obs(1_500);
                o.interaction_prompt = Some("Press X to Talk".to_string());
                o
            },
            {
                let mut o = base_obs(2_000);
                o.dialogue_open = true;
                o.dialogue_text = Some("Page one".to_string());
                o
            },
            {
                let mut o = base_obs(2_500);
                o.dialogue_open = true;
                o.dialogue_is_final = true;
                o.reward_screen_visible = true;
                o
            },
        ];
        for obs in &trace {
            let decision = planner.step(obs);
            assert!(
                matches!(
                    decision,
                    FetchQuestStepDecision::ObserveOnly {
                        physical_dispatch_proposed: false,
                        ..
                    }
                ),
                "Observe mode must never emit a proposal: {decision:?}"
            );
        }
    }

    #[test]
    fn negative_controls_halt_fail_closed_with_exact_reasons() {
        // 1. Duplicate dialogue page halts.
        let mut p_dup = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        let mut d1 = base_obs(1_000);
        d1.dialogue_open = true;
        d1.dialogue_text = Some("Same page".to_string());
        let _ = p_dup.step(&d1);
        let mut d2 = base_obs(1_500);
        d2.dialogue_open = true;
        d2.dialogue_text = Some("Same page".to_string());
        assert_eq!(
            p_dup.step(&d2),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::DuplicateDialoguePage)
        );

        // 2. Premature reward screen halts.
        let mut p_rew = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        let mut r1 = base_obs(1_000);
        r1.dialogue_open = true;
        r1.dialogue_is_final = false;
        r1.reward_screen_visible = true;
        assert_eq!(
            p_rew.step(&r1),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::PrematureOrAmbiguousReward)
        );

        // 3. Unmapped target with no fresh arrow halts.
        let mut p_unmapped = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        let mut u1 = base_obs(1_000);
        u1.objective_text = Some("Talk To Mysterious Stranger in Mooshu".to_string());
        assert!(matches!(
            p_unmapped.step(&u1),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::UnmappedTargetWithoutArrow { .. })
        ));

        // 4. Missing target identity, loading, focus loss, takeover, combat, and unread vitals halt.
        let mut bad_pid = base_obs(1_000);
        bad_pid.target_pid = None;
        assert_eq!(
            FetchQuestPlanner::new(base_config(FetchQuestPermission::Play)).step(&bad_pid),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::TargetIdentityMismatch)
        );

        let mut loading = base_obs(1_000);
        loading.loading = Some(true);
        assert_eq!(
            FetchQuestPlanner::new(base_config(FetchQuestPermission::Play)).step(&loading),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::LoadingOrUnknownLoading)
        );

        let mut focus = base_obs(1_000);
        focus.window_focused = false;
        assert_eq!(
            FetchQuestPlanner::new(base_config(FetchQuestPermission::Play)).step(&focus),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::FocusLost)
        );

        let mut takeover = base_obs(1_000);
        takeover.user_takeover_active = true;
        assert_eq!(
            FetchQuestPlanner::new(base_config(FetchQuestPermission::Play)).step(&takeover),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::UserTakeover)
        );

        let mut unread_hp = base_obs(1_000);
        unread_hp.health_ratio = None;
        assert_eq!(
            FetchQuestPlanner::new(base_config(FetchQuestPermission::Play)).step(&unread_hp),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::UnreadVitals)
        );

        // 5. Loop guard trips when same objective repeats past max_repeat_same_key.
        let mut p_loop = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        let _ = p_loop.step(&base_obs(1_000));
        p_loop.reset_for_next_objective();
        let _ = p_loop.step(&base_obs(2_000));
        p_loop.reset_for_next_objective();
        assert_eq!(
            p_loop.step(&base_obs(3_000)),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::LoopGuardTripped)
        );
    }

    #[test]
    fn unrelated_tracked_quest_objective_change_never_counts_as_journal_advance() {
        let advance_to_verify = || {
            let mut planner = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
            let _ = planner.step(&base_obs(1_000));
            let mut turn_in = base_obs(1_500);
            turn_in.dialogue_open = true;
            turn_in.dialogue_is_final = true;
            turn_in.reward_screen_visible = true;
            let _ = planner.step(&turn_in);
            assert_eq!(planner.phase(), FetchQuestPhase::VerifyJournalAdvance);
            planner
        };

        // 1. Same objective text change from an unrelated tracked quest must halt TrackedQuestMismatch.
        let mut p_unrelated = advance_to_verify();
        let mut unrelated_obs = base_obs(2_000);
        unrelated_obs.quest_title = Some("Side Errand in Cyclops Lane".to_string());
        unrelated_obs.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        assert_eq!(
            p_unrelated.step(&unrelated_obs),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::TrackedQuestMismatch {
                expected: "The Lore of Magic".to_string(),
                observed: "Side Errand in Cyclops Lane".to_string(),
            })
        );
        assert_eq!(p_unrelated.phase(), FetchQuestPhase::Halted);

        // 2. Even `quest_completed=true` attributed to an unrelated quest title must fail closed.
        let mut p_unrelated_done = advance_to_verify();
        let mut unrelated_done = base_obs(2_000);
        unrelated_done.quest_title = Some("Side Errand in Cyclops Lane".to_string());
        unrelated_done.quest_completed = true;
        assert_eq!(
            p_unrelated_done.step(&unrelated_done),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::TrackedQuestMismatch {
                expected: "The Lore of Magic".to_string(),
                observed: "Side Errand in Cyclops Lane".to_string(),
            })
        );

        // 3. Missing quest title with changed objective text (and quest_completed=false) cannot
        //    prove which quest changed, so it stays in AwaitVerification rather than Completing.
        let mut p_missing_title = advance_to_verify();
        let mut missing_title = base_obs(2_000);
        missing_title.quest_title = None;
        missing_title.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        assert!(matches!(
            p_missing_title.step(&missing_title),
            FetchQuestStepDecision::AwaitVerification {
                phase: FetchQuestPhase::VerifyJournalAdvance,
                ..
            }
        ));

        // 4. Stale objective timestamp in VerifyJournalAdvance must not count as a fresh advance.
        let mut p_stale = advance_to_verify();
        let mut stale_change = base_obs(10_000);
        stale_change.objective_observed_ms = 1_000;
        stale_change.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        assert!(matches!(
            p_stale.step(&stale_change),
            FetchQuestStepDecision::AwaitVerification {
                phase: FetchQuestPhase::VerifyJournalAdvance,
                ..
            }
        ));

        // A completion flag with no quest title, or on a stale reading, proves nothing.
        for (title, observed_ms) in [(None, 2_000), (Some("The Lore of Magic"), 0)] {
            let mut p = advance_to_verify();
            let mut claim = base_obs(2_000);
            claim.quest_title = title.map(str::to_string);
            claim.objective_observed_ms = observed_ms;
            claim.quest_completed = true;
            assert!(matches!(
                p.step(&claim),
                FetchQuestStepDecision::AwaitVerification { .. }
            ));
        }
        let mut p_done = advance_to_verify();
        let mut done = base_obs(2_000);
        done.quest_completed = true;
        assert!(matches!(
            p_done.step(&done),
            FetchQuestStepDecision::Completed(_)
        ));

        // 5. Positive control: matching quest title (case-insensitive) + fresh changed objective completes.
        let mut p_ok = advance_to_verify();
        let mut same_quest = base_obs(2_000);
        same_quest.quest_title = Some("the lore of magic".to_string());
        same_quest.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        assert!(matches!(
            p_ok.step(&same_quest),
            FetchQuestStepDecision::Completed(_)
        ));
    }

    #[test]
    fn quest_id_and_stage_id_disambiguate_identical_titles_and_repeated_objective_text() {
        let advance_bound_to_verify = |quest_id: &str, stage_id: &str| {
            let mut planner = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
            let mut o1 = base_obs(1_000);
            o1.quest_id = Some(quest_id.to_string());
            o1.stage_id = Some(stage_id.to_string());
            let _ = planner.step(&o1);
            let mut turn_in = base_obs(1_500);
            turn_in.quest_id = Some(quest_id.to_string());
            turn_in.stage_id = Some(stage_id.to_string());
            turn_in.dialogue_open = true;
            turn_in.dialogue_is_final = true;
            turn_in.reward_screen_visible = true;
            let _ = planner.step(&turn_in);
            assert_eq!(planner.phase(), FetchQuestPhase::VerifyJournalAdvance);
            planner
        };

        // 1. Identical display title ("The Lore of Magic") and changed objective text, but a
        //    DIFFERENT quest_id -> must halt TrackedQuestMismatch (even if quest_completed=true).
        let mut p_id_mismatch = advance_bound_to_verify("wc-quest-101", "stage-1");
        let mut other_id = base_obs(2_000);
        other_id.quest_id = Some("wc-quest-202".to_string());
        other_id.stage_id = Some("stage-2".to_string());
        other_id.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        other_id.quest_completed = true;
        assert_eq!(
            p_id_mismatch.step(&other_id),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::TrackedQuestMismatch {
                expected: "wc-quest-101".to_string(),
                observed: "wc-quest-202".to_string(),
            })
        );

        // 2. Same quest_id + same title + IDENTICAL objective text, but advanced stage_id
        //    ("stage-1" -> "stage-2") -> verified completion with both stage IDs recorded!
        let mut p_stage = advance_bound_to_verify("wc-quest-101", "stage-1");
        let mut next_stage = base_obs(2_000);
        next_stage.quest_id = Some("wc-quest-101".to_string());
        next_stage.stage_id = Some("stage-2".to_string());
        match p_stage.step(&next_stage) {
            FetchQuestStepDecision::Completed(receipt) => {
                assert!(receipt.verified_postcondition);
                assert_eq!(receipt.quest_id.as_deref(), Some("wc-quest-101"));
                assert_eq!(receipt.previous_stage_id.as_deref(), Some("stage-1"));
                assert_eq!(receipt.next_stage_id.as_deref(), Some("stage-2"));
                assert_eq!(
                    receipt.next_objective.as_deref(),
                    Some("Talk To Merle Ambrose in The Commons")
                );
            }
            other => panic!("expected Completed on stage advance, got {other:?}"),
        }

        // 3. Bound quest_id missing (`None`) on VerifyJournalAdvance with same title must NOT
        //    complete on objective/stage change (stays AwaitVerification).
        let mut p_missing_id = advance_bound_to_verify("wc-quest-101", "stage-1");
        let mut missing_id = base_obs(2_000);
        missing_id.quest_id = None;
        missing_id.stage_id = Some("stage-2".to_string());
        missing_id.objective_text = Some("Talk To Bartleby in Ravenwood".to_string());
        assert!(matches!(
            p_missing_id.step(&missing_id),
            FetchQuestStepDecision::AwaitVerification {
                phase: FetchQuestPhase::VerifyJournalAdvance,
                ..
            }
        ));

        // 4. Loop guard does NOT falsely trip across independent quest IDs or distinct stage IDs
        //    sharing identical objective text, while repeating the SAME (quest_id, stage_id) trips.
        let mut p_loop = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        for (i, (qid, sid)) in [
            ("wc-quest-1", "stage-1"),
            ("wc-quest-1", "stage-2"),
            ("wc-quest-2", "stage-1"),
            ("wc-quest-3", "stage-1"),
        ]
        .iter()
        .enumerate()
        {
            if i > 0 {
                p_loop.reset_for_next_objective();
            }
            let mut o = base_obs(1_000 + (i as u64) * 1_000);
            o.quest_id = Some((*qid).to_string());
            o.stage_id = Some((*sid).to_string());
            let d = p_loop.step(&o);
            assert!(
                !matches!(d, FetchQuestStepDecision::Halted(_)),
                "distinct ({qid}, {sid}) must not trip loop guard: {d:?}"
            );
        }
        // Now repeat ("wc-quest-1", "stage-1") twice more to exceed max_repeat_same_key (=2).
        p_loop.reset_for_next_objective();
        let mut repeat1 = base_obs(6_000);
        repeat1.quest_id = Some("wc-quest-1".to_string());
        repeat1.stage_id = Some("stage-1".to_string());
        assert!(!matches!(
            p_loop.step(&repeat1),
            FetchQuestStepDecision::Halted(_)
        ));
        p_loop.reset_for_next_objective();
        let mut repeat2 = base_obs(7_000);
        repeat2.quest_id = Some("wc-quest-1".to_string());
        repeat2.stage_id = Some("stage-1".to_string());
        assert_eq!(
            p_loop.step(&repeat2),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::LoopGuardTripped)
        );
    }

    #[test]
    fn emitted_envelopes_require_observed_mana_and_halted_planner_preserves_original_reason() {
        use maelstrom_core::adapter_manifest::AdapterManifest;
        use maelstrom_core::operation_envelope::{
            FactEvaluationContext, FunctionRequestRouter, FunctionResolutionOutcome,
        };

        // 1. Emitted envelope includes both vital.health_ratio and vital.mana_ratio preconditions,
        //    and executor-side evaluation fails closed when mana observation is lost.
        let mut planner = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        let envelope = match planner.step(&base_obs(1_000)) {
            FetchQuestStepDecision::ProposeEnvelope { envelope, .. } => envelope,
            other => panic!("expected ProposeEnvelope, got {other:?}"),
        };
        assert_eq!(envelope.payload.preconditions.len(), 2);
        assert!(envelope.payload.preconditions.iter().any(|p| matches!(
            p,
            FactPrecondition::RatioAtLeast { fact_id, .. } if fact_id == "vital.health_ratio"
        )));
        assert!(envelope.payload.preconditions.iter().any(|p| matches!(
            p,
            FactPrecondition::RatioAtLeast { fact_id, .. } if fact_id == "vital.mana_ratio"
        )));

        let mut router = FunctionRequestRouter::default();
        let manifest = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "w101",
                "pack_revision": "0.1.0",
                "requires_functions": {
                    "NavigateToAnchor": { "trigger": { "Key": 87 }, "revision": 1, "status": "Verified", "provenance": "ManualSeed" }
                }
            }"#,
        )
        .expect("manifest");
        let mut ctx_missing_mana = FactEvaluationContext::default();
        ctx_missing_mana
            .ratios
            .insert("vital.health_ratio".to_string(), 0.95);
        let receipt_missing = router.resolve(&envelope, &manifest, &ctx_missing_mana, None);
        assert!(
            matches!(
                receipt_missing.outcome,
                FunctionResolutionOutcome::RejectedPrecondition {
                    failed_index: 1,
                    ref reason,
                } if reason.contains("vital.mana_ratio")
            ),
            "expected mana precondition failure, got {:?}",
            receipt_missing.outcome
        );

        // With both health and mana observed (including legitimately 0.0 mana), preconditions pass.
        let mut fresh_env = envelope.clone();
        fresh_env.idempotency_key = "corr-fetch-01:fetch:NavigateToAnchor:with-mana".to_string();
        let mut ctx_with_mana = ctx_missing_mana.clone();
        ctx_with_mana
            .ratios
            .insert("vital.mana_ratio".to_string(), 0.0);
        let receipt_ok = router.resolve(&fresh_env, &manifest, &ctx_with_mana, None);
        assert!(
            !matches!(
                receipt_ok.outcome,
                FunctionResolutionOutcome::RejectedPrecondition { .. }
            ),
            "observed mana >= 0.0 should satisfy precondition, got {:?}",
            receipt_ok.outcome
        );

        // 2. Subsequent ticks after ANY halt preserve the original FetchQuestStopReason without
        //    masking it as StepBudgetExhausted or consuming additional step budget.
        let mut p_halt = FetchQuestPlanner::new(base_config(FetchQuestPermission::Play));
        let mut dup1 = base_obs(1_000);
        dup1.dialogue_open = true;
        dup1.dialogue_text = Some("Repeated line".to_string());
        let _ = p_halt.step(&dup1);
        let mut dup2 = base_obs(1_500);
        dup2.dialogue_open = true;
        dup2.dialogue_text = Some("Repeated line".to_string());
        assert_eq!(
            p_halt.step(&dup2),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::DuplicateDialoguePage)
        );
        let steps_at_halt = p_halt.total_steps();
        // Follow-up tick with clean observation MUST still report DuplicateDialoguePage!
        assert_eq!(
            p_halt.step(&base_obs(2_000)),
            FetchQuestStepDecision::Halted(FetchQuestStopReason::DuplicateDialoguePage)
        );
        assert_eq!(p_halt.total_steps(), steps_at_halt);
        // Resetting clears the latch so a new cycle can proceed.
        p_halt.reset_for_next_objective();
        assert!(matches!(
            p_halt.step(&base_obs(2_500)),
            FetchQuestStepDecision::ProposeEnvelope { .. }
        ));
    }
}
