//! `universal_goal`: Game-neutral Universal Goal IR, frozen 12-verb capability vocabulary,
//! declarative `BuildSpec`, advisory `SoftProfile` vs. live `ExactIdentityRef` fence, and
//! deterministic `WorkspacePortfolioScheduler` (`PROP-UNIVERSAL-GOAL-01`).
//!
//! # Architecture & Safety Boundaries
//! - **Kernel ring (`0/0/0` GlassBox):** Zero OS APIs, zero ambient clocks/env/threads,
//!   zero `unsafe`, zero non-test `unwrap`/`expect`.
//! - **Facts != Authority != Actions:** `UniversalGoal` and `BuildSpec` describe *what* must
//!   become true and *which* bound adapter capabilities are required. They never dispatch OS
//!   input directly.
//! - **Fail-closed by construction:** Free-form `Custom` goals (`is_custom_unverified == true`),
//!   unbound capability IDs, and non-finite utility inputs are deterministically rejected.
//! - **Hard safety vetoes preempt utility math:** Safety-floor flags (e.g., Crown Shop /
//!   `FLOOR_DENIED_ACTIONS`), recovery holds, single-lease conflicts, and unverified exact
//!   identities veto a candidate *before* utility scoring.
//! - **Cooldown fairness invariant:** Only a *verified successful* completion consumes a
//!   goal's cooldown window; failed or interrupted attempts never consume cooldowns.

#![forbid(unsafe_code)]

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.goals.universal-ir",
        inputs: &["goal-intents"],
        outputs: &["capability-steps", "schedule"],
        subscribes: &[crate::data_service::DataTopic::Intent],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Current canonical schema version for declarative `BuildSpec` payloads.
pub const BUILD_SPEC_SCHEMA_VERSION: u32 = 1;

/// Minimum denominator clamp for portfolio utility scoring (`PROP-UNIVERSAL-GOAL-01`).
/// Prevents division by zero or unstable blow-up when cost estimates approach zero.
pub const MIN_UTILITY_DENOMINATOR: f64 = 1e-3;

/// Mapping target onto Maelstrom's 7 `ontology.rs` reality primitives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OntologyPrimitive {
    /// Bounded continuous or topological coordinate frame (`Manifold`).
    Manifold,
    /// Identifiable occupant with volume/state (`Entity`).
    Entity,
    /// Proximity/focus-gated interaction surface (`Affordance`).
    Affordance,
    /// Directed non-Euclidean link or fast-travel shortcut (`Connector`).
    Connector,
    /// Cost/threat scalar or vector field (`Hazard` / `Field`).
    HazardField,
    /// Quantified internal reservoir governing feasibility (`Resource` / `Budget`).
    ResourceBudget,
    /// Grounded observable assertion with confidence/freshness (`Predicate`).
    Predicate,
}

/// Frozen 12-verb universal capability vocabulary (`PROP-UNIVERSAL-GOAL-01`).
///
/// Every verb must bind to a concrete adapter capability in a verified game pack (`.mpck` /
/// `AdapterManifest`) before execution; unbound verbs fail closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CapabilityVerb {
    /// Read sensors, HUD, or world state without mutating the target.
    Observe,
    /// Traverse a manifold or connector toward a destination.
    Navigate,
    /// Collect, harvest, loot, or withdraw a resource/item.
    Acquire,
    /// Equip, craft, recharge, or ready a tool/deck/item.
    PrepareTool,
    /// Clear, flatten, unlock, or stage a target site/plot.
    PrepareSite,
    /// Neutralize or evade a hazard/encounter to secure an area.
    Secure,
    /// Place, cast, toggle, transfer, or modify a target affordance.
    Manipulate,
    /// Interact with NPC dialogue, menu, or structured UI prompt.
    Communicate,
    /// Hold cleanly until a timer, cooldown, or external condition clears.
    Wait,
    /// Assert observable postconditions against live evidence.
    Verify,
    /// Persist telemetry, receipts, or timeline evidence.
    Record,
    /// Yield control to human operator or diagnostic tier on anomaly.
    Escalate,
}

impl CapabilityVerb {
    /// Returns the primary `ontology.rs` primitive governed by this verb.
    pub const fn ontology_primitive(self) -> OntologyPrimitive {
        match self {
            Self::Observe | Self::Verify | Self::Record => OntologyPrimitive::Predicate,
            Self::Navigate => OntologyPrimitive::Manifold,
            Self::Acquire | Self::PrepareTool => OntologyPrimitive::ResourceBudget,
            Self::PrepareSite | Self::Manipulate => OntologyPrimitive::Affordance,
            Self::Secure => OntologyPrimitive::HazardField,
            Self::Communicate => OntologyPrimitive::Entity,
            Self::Wait => OntologyPrimitive::Connector,
            Self::Escalate => OntologyPrimitive::Predicate,
        }
    }

    /// Returns `true` if this verb mutates target game/workspace state and therefore requires
    /// active lease authority and verified `ExactIdentityRef` when identity-gated.
    pub const fn is_mutating(self) -> bool {
        match self {
            Self::Observe | Self::Wait | Self::Verify | Self::Record | Self::Escalate => false,
            Self::Navigate
            | Self::Acquire
            | Self::PrepareTool
            | Self::PrepareSite
            | Self::Secure
            | Self::Manipulate
            | Self::Communicate => true,
        }
    }
}

/// Scope tier in the layered goal hierarchy (`Account -> Workspace -> Activity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GoalScope {
    /// Multi-workspace or multi-character account-wide objective.
    Account,
    /// Single game workspace or single character/world objective.
    Workspace,
    /// Bounded task/routine inside a workspace (e.g., garden sweep, farm build).
    Activity,
}

/// Live-observed exact identity reference.
///
/// Strictly separated from advisory [`SoftProfile`]: mutating actions (character switches,
/// bank transfers, irreversible builds) must check `matches_verified(...)` against fresh live
/// observation rather than cached profile assumptions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExactIdentityRef {
    /// Canonical workspace ID (e.g., `"w101"`, `"minecraft"`, `"dodge"`).
    pub workspace_id: String,
    /// Exact target entity/character/world identifier (e.g., `"wizard:fire_170"`).
    pub entity_id: String,
    /// Human-readable label for audit logs.
    pub display_name: String,
    /// Caller-supplied monotonic observation timestamp in milliseconds.
    pub observed_epoch_ms: u64,
    /// `true` only when live observation confirmed this exact identity without ambiguity.
    pub verified: bool,
}

impl ExactIdentityRef {
    /// Returns `true` iff this identity was freshly verified and matches the expected target.
    pub fn matches_verified(&self, expected_workspace: &str, expected_entity_id: &str) -> bool {
        self.verified
            && self.workspace_id == expected_workspace
            && self.entity_id == expected_entity_id
    }
}

/// Persisted advisory profile used solely for planning and utility ranking.
///
/// # Safety Boundary
/// A `SoftProfile` NEVER carries actuation authority and NEVER satisfies
/// `ExactIdentityRef::matches_verified`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoftProfile {
    /// Unique profile identifier (e.g., `"wizard_slot_1"`, `"mc_survival_main"`).
    pub profile_id: String,
    /// Workspace this advisory profile belongs to.
    pub workspace_id: String,
    /// Declarative capability/role tags (e.g., `"stacked_garden"`, `"redstone_builder"`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Advisory estimated energy/stamina available (0.0..=1.0 normalized or raw units).
    pub estimated_energy: f64,
    /// Advisory preferred loadout or deck tag.
    #[serde(default)]
    pub preferred_loadout: Option<String>,
    /// Historical verified completion rate in `[0.0, 1.0]`.
    pub historical_success_rate: f64,
}

/// Single capability step inside a [`UniversalGoal`] or [`BuildPhase`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityStep {
    /// Frozen universal verb.
    pub verb: CapabilityVerb,
    /// Concrete adapter capability ID that must exist in the workspace's verified manifest.
    pub adapter_capability_id: String,
    /// Optional target entity/affordance/zone label for auditability.
    #[serde(default)]
    pub target_label: Option<String>,
}

/// Bounded resource and attempt budget for a [`UniversalGoal`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalBudget {
    /// Maximum wall-clock execution window in milliseconds.
    pub max_duration_ms: u64,
    /// Maximum bounded retry attempts before escalating.
    pub max_attempts: u32,
    /// Maximum energy/resource cost permitted for this run.
    pub max_energy_cost: f64,
    /// Cooldown duration in milliseconds applied *only* after a verified successful run.
    pub cooldown_ms: u64,
}

/// Hard safety and domain constraints attached to a [`UniversalGoal`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalConstraints {
    /// Explicit actions forbidden during this goal (in addition to global floor denials).
    #[serde(default)]
    pub forbidden_actions: Vec<String>,
    /// Inventory/item tags that must never be moved, sold, or consumed.
    #[serde(default)]
    pub locked_inventory_tags: Vec<String>,
    /// If `true`, any mutating step requires a verified [`ExactIdentityRef`].
    pub require_exact_identity: bool,
    /// If `true`, completion requires observable postcondition verification.
    pub require_verified_postcondition: bool,
}

/// Evidence requirements gating promotion and completion receipts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceGate {
    /// Whether offline replay verification is required prior to live promotion.
    pub require_replay_verification: bool,
    /// Minimum postcondition confidence in `[0.0, 1.0]`.
    pub min_postcondition_confidence: f64,
    /// Whether every dispatched step must emit a hash-chained receipt.
    pub require_receipt_chain: bool,
}

/// Canonical game-neutral goal IR (`PROP-UNIVERSAL-GOAL-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UniversalGoal {
    /// Unique stable identifier for this goal.
    pub goal_id: String,
    /// Target workspace identifier (e.g., `"w101"`, `"minecraft"`, `"dodge"`).
    pub workspace_id: String,
    /// Hierarchy tier (`Account`, `Workspace`, or `Activity`).
    pub scope: GoalScope,
    /// Ordered capability steps compiled to concrete adapter capability IDs.
    pub verb_steps: Vec<CapabilityStep>,
    /// Live-verified exact identity (required for identity-gated mutating goals).
    #[serde(default)]
    pub exact_identity: Option<ExactIdentityRef>,
    /// Observable predicates that prove goal completion.
    #[serde(default)]
    pub target_predicates: Vec<String>,
    /// Hard safety & inventory constraints.
    pub constraints: GoalConstraints,
    /// Time, attempt, energy, and cooldown budget.
    pub budget: GoalBudget,
    /// Verification & receipt evidence gate.
    pub evidence_gate: EvidenceGate,
    /// Relative priority multiplier (must be finite and `>= 0.0`).
    pub priority_weight: f64,
    /// Fail-closed flag for unverified free-form `Custom` intents.
    #[serde(default)]
    pub is_custom_unverified: bool,
}

/// Validation failure for [`UniversalGoal::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalValidationError {
    /// `goal_id` or `workspace_id` is blank.
    MissingIdentifier(&'static str),
    /// Free-form `Custom` goal failed closed.
    UnverifiedCustomGoal,
    /// Goal declares zero capability steps.
    EmptyVerbSteps,
    /// A step references an empty or unbound adapter capability ID.
    UnboundCapability {
        /// Zero-based index of the offending step.
        step_index: usize,
        /// The unbound capability identifier.
        capability_id: String,
    },
    /// Goal has mutating steps and requires exact identity, but none is verified.
    MissingVerifiedExactIdentity,
    /// Priority weight or confidence threshold is non-finite or out of range.
    InvalidNumericParameter(&'static str),
}

impl UniversalGoal {
    /// Returns `true` if any step in `verb_steps` mutates target state.
    pub fn has_mutating_steps(&self) -> bool {
        self.verb_steps.iter().any(|s| s.verb.is_mutating())
    }

    /// Validates this goal fail-closed against the workspace's bound adapter capabilities.
    pub fn validate(&self, bound_capabilities: &[String]) -> Result<(), GoalValidationError> {
        if self.goal_id.trim().is_empty() {
            return Err(GoalValidationError::MissingIdentifier("goal_id"));
        }
        if self.workspace_id.trim().is_empty() {
            return Err(GoalValidationError::MissingIdentifier("workspace_id"));
        }
        if self.is_custom_unverified {
            return Err(GoalValidationError::UnverifiedCustomGoal);
        }
        if self.verb_steps.is_empty() {
            return Err(GoalValidationError::EmptyVerbSteps);
        }
        if !self.priority_weight.is_finite() || self.priority_weight < 0.0 {
            return Err(GoalValidationError::InvalidNumericParameter(
                "priority_weight",
            ));
        }
        if !self.evidence_gate.min_postcondition_confidence.is_finite()
            || !(0.0..=1.0).contains(&self.evidence_gate.min_postcondition_confidence)
        {
            return Err(GoalValidationError::InvalidNumericParameter(
                "min_postcondition_confidence",
            ));
        }
        if !self.budget.max_energy_cost.is_finite() || self.budget.max_energy_cost < 0.0 {
            return Err(GoalValidationError::InvalidNumericParameter(
                "max_energy_cost",
            ));
        }
        for (idx, step) in self.verb_steps.iter().enumerate() {
            let cap = step.adapter_capability_id.trim();
            if cap.is_empty() || !bound_capabilities.iter().any(|b| b == cap) {
                return Err(GoalValidationError::UnboundCapability {
                    step_index: idx,
                    capability_id: step.adapter_capability_id.clone(),
                });
            }
        }
        if self.constraints.require_exact_identity && self.has_mutating_steps() {
            let identity_ok = self
                .exact_identity
                .as_ref()
                .map(|id| id.verified && id.workspace_id == self.workspace_id)
                .unwrap_or(false);
            if !identity_ok {
                return Err(GoalValidationError::MissingVerifiedExactIdentity);
            }
        }
        Ok(())
    }
}

/// Quantified material prerequisite in a declarative [`BuildSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialRequirement {
    /// Canonical item/resource identifier.
    pub item_id: String,
    /// Minimum quantity required before starting construction.
    pub quantity: u32,
}

/// Ordered phase inside a declarative [`BuildSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildPhase {
    /// Unique phase identifier within the spec.
    pub phase_id: String,
    /// Human-readable phase summary.
    pub description: String,
    /// Ordered capability steps executed in this phase.
    pub steps: Vec<CapabilityStep>,
    /// Observable predicates proving this phase completed.
    #[serde(default)]
    pub postconditions: Vec<String>,
}

/// Declarative failure mode and bounded recovery hint in a [`BuildSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildFailureMode {
    /// Observable trigger predicate (e.g., `"inventory_full"`, `"hostile_mob_near"`).
    pub trigger_predicate: String,
    /// Recovery verb (`Secure`, `Acquire`, `Wait`, or `Escalate`).
    pub recovery_verb: CapabilityVerb,
    /// Human-readable operator rationale.
    pub rationale: String,
}

/// Versioned, game-neutral multi-phase construction/setup specification (`PROP-UNIVERSAL-GOAL-01`).
///
/// Expresses complex setups (e.g., W101 stacked 69-plot garden, Minecraft redstone wheat farm)
/// purely as data validated against bound adapter capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSpec {
    /// Stable specification ID (e.g., `"mc.redstone_wheat_farm.v1"`).
    pub spec_id: String,
    /// Schema version (must equal [`BUILD_SPEC_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Target workspace identifier.
    pub workspace_id: String,
    /// Human-readable title.
    pub title: String,
    /// Required materials/reagents.
    #[serde(default)]
    pub materials: Vec<MaterialRequirement>,
    /// Required tools/spells/equipment tags.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Ordered build phases.
    pub phases: Vec<BuildPhase>,
    /// Final observable acceptance predicates proving the build succeeded.
    pub acceptance_predicates: Vec<String>,
    /// Known failure modes and bounded recovery verbs.
    #[serde(default)]
    pub failure_modes: Vec<BuildFailureMode>,
}

/// Deterministic validation summary for [`BuildSpec::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSpecValidationReport {
    /// `true` iff zero validation errors were detected.
    pub ok: bool,
    /// Specification ID echoed for audit logs.
    pub spec_id: String,
    /// Workspace ID echoed for audit logs.
    pub workspace_id: String,
    /// Total number of capability steps across all phases.
    pub total_steps: usize,
    /// Number of mutating steps across all phases.
    pub mutating_steps: usize,
    /// Sorted unique list of `CapabilityVerb`s referenced by the spec.
    pub referenced_verbs: Vec<CapabilityVerb>,
    /// Deterministic list of validation error messages.
    pub errors: Vec<String>,
}

impl BuildSpec {
    /// Validates this `BuildSpec` fail-closed. If `bound_capabilities` is non-empty, every
    /// step's `adapter_capability_id` must match an entry in `bound_capabilities`.
    pub fn validate(&self, bound_capabilities: &[String]) -> BuildSpecValidationReport {
        let mut errors = Vec::new();
        let mut total_steps = 0usize;
        let mut mutating_steps = 0usize;
        let mut referenced_verbs: Vec<CapabilityVerb> = Vec::new();

        if self.spec_id.trim().is_empty() {
            errors.push("spec_id must not be empty".to_string());
        }
        if self.workspace_id.trim().is_empty() {
            errors.push("workspace_id must not be empty".to_string());
        }
        if self.schema_version != BUILD_SPEC_SCHEMA_VERSION {
            errors.push(format!(
                "unsupported schema_version {} (expected {})",
                self.schema_version, BUILD_SPEC_SCHEMA_VERSION
            ));
        }
        if self.phases.is_empty() {
            errors.push("build spec must declare at least one phase".to_string());
        }
        if self.acceptance_predicates.is_empty() {
            errors.push("build spec must declare at least one acceptance_predicate".to_string());
        }
        for mat in &self.materials {
            if mat.item_id.trim().is_empty() || mat.quantity == 0 {
                errors.push(format!(
                    "invalid material requirement '{}' (qty={})",
                    mat.item_id, mat.quantity
                ));
            }
        }

        let mut seen_phase_ids: Vec<&str> = Vec::new();
        for (p_idx, phase) in self.phases.iter().enumerate() {
            let pid = phase.phase_id.trim();
            if pid.is_empty() {
                errors.push(format!("phase[{p_idx}] has empty phase_id"));
            } else if seen_phase_ids.contains(&pid) {
                errors.push(format!("duplicate phase_id '{pid}'"));
            } else {
                seen_phase_ids.push(pid);
            }
            if phase.steps.is_empty() {
                errors.push(format!(
                    "phase '{}' has no capability steps",
                    phase.phase_id
                ));
            }
            for (s_idx, step) in phase.steps.iter().enumerate() {
                total_steps += 1;
                if step.verb.is_mutating() {
                    mutating_steps += 1;
                }
                if !referenced_verbs.contains(&step.verb) {
                    referenced_verbs.push(step.verb);
                }
                let cap = step.adapter_capability_id.trim();
                if cap.is_empty() {
                    errors.push(format!(
                        "phase '{}' step[{s_idx}] has empty adapter_capability_id",
                        phase.phase_id
                    ));
                } else if !bound_capabilities.is_empty()
                    && !bound_capabilities.iter().any(|b| b == cap)
                {
                    errors.push(format!(
                        "phase '{}' step[{s_idx}] references unbound capability '{cap}'",
                        phase.phase_id
                    ));
                }
            }
        }
        referenced_verbs.sort();

        BuildSpecValidationReport {
            ok: errors.is_empty(),
            spec_id: self.spec_id.clone(),
            workspace_id: self.workspace_id.clone(),
            total_steps,
            mutating_steps,
            referenced_verbs,
            errors,
        }
    }
}

/// Hard safety veto reason returned *before* utility ranking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VetoReason {
    /// Global safety floor is active (e.g., Crown prompt / `FLOOR_DENIED_ACTIONS`).
    SafetyFloorActive,
    /// Host is currently in a recovery hold; no new goal may be scheduled.
    RecoveryHoldActive,
    /// Another workspace/target currently holds the single active input lease.
    LeaseConflict,
    /// Goal is flagged `is_custom_unverified` and fails closed.
    UnverifiedCustomGoal,
    /// Mutating identity-gated goal lacks a live-verified `ExactIdentityRef`.
    UnverifiedExactIdentity,
    /// Goal is still within its cooldown window from a prior *verified successful* run.
    CooldownActive,
    /// One or more utility inputs were NaN, infinite, or negative cost.
    NonFiniteUtilityInput,
}

/// GlassBox term-by-term breakdown of the portfolio utility score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UtilityBreakdown {
    /// Expected reward / progression value.
    pub value: f64,
    /// Raw sum `time_cost + energy_cost + risk_cost + uncertainty_cost`.
    pub raw_cost_sum: f64,
    /// Clamped denominator `max(raw_cost_sum, MIN_UTILITY_DENOMINATOR)`.
    pub clamped_denominator: f64,
    /// Ratio `value / clamped_denominator`.
    pub value_per_cost: f64,
    /// Urgency bonus for approaching deadlines.
    pub deadline_bonus: f64,
    /// Readiness bonus when cooldown/energy window is freshly available.
    pub cooldown_readiness_bonus: f64,
    /// Final composite utility score.
    pub total_utility: f64,
}

/// Candidate entry supplied to [`WorkspacePortfolioScheduler::evaluate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortfolioCandidate {
    /// The canonical universal goal being evaluated.
    pub goal: UniversalGoal,
    /// Optional advisory soft profile (used for ranking context only, never identity proof).
    #[serde(default)]
    pub soft_profile: Option<SoftProfile>,
    /// Expected value of completing this goal.
    pub value: f64,
    /// Estimated time cost (`>= 0.0`).
    pub time_cost: f64,
    /// Estimated energy/resource cost (`>= 0.0`).
    pub energy_cost: f64,
    /// Estimated risk cost (`>= 0.0`).
    pub risk_cost: f64,
    /// Estimated epistemic uncertainty cost (`>= 0.0`).
    pub uncertainty_cost: f64,
    /// Deadline urgency bonus (`>= 0.0`).
    pub deadline_bonus: f64,
    /// Cooldown readiness bonus (`>= 0.0`).
    pub cooldown_readiness_bonus: f64,
    /// Timestamp of the last *verified successful* completion (consumes cooldown).
    #[serde(default)]
    pub last_verified_success_ms: Option<u64>,
    /// Timestamp of the last *failed/interrupted* attempt (NEVER consumes cooldown).
    #[serde(default)]
    pub last_failed_attempt_ms: Option<u64>,
}

/// Runtime safety & lease context passed into [`WorkspacePortfolioScheduler::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortfolioEvalContext {
    /// Caller-supplied monotonic clock timestamp in milliseconds.
    pub now_ms: u64,
    /// Currently active single-owner lease holder (`workspace_id` or target key), if any.
    #[serde(default)]
    pub active_lease_owner: Option<String>,
    /// `true` if any global safety floor veto (e.g., Crown prompt) is active.
    pub safety_veto_active: bool,
    /// `true` if the host is in a recovery hold.
    pub recovery_hold_active: bool,
}

/// Evaluation outcome for a single [`PortfolioCandidate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateEvaluation {
    /// Goal identifier.
    pub goal_id: String,
    /// Workspace identifier.
    pub workspace_id: String,
    /// Hard veto reason, if rejected prior to ranking.
    pub vetoed_by: Option<VetoReason>,
    /// Composite utility score if eligible (`None` when vetoed).
    pub utility_score: Option<f64>,
    /// Full GlassBox term-by-term breakdown if eligible (`None` when vetoed).
    pub breakdown: Option<UtilityBreakdown>,
}

/// Deterministic output of [`WorkspacePortfolioScheduler::evaluate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortfolioEvalResult {
    /// Winning goal ID (strictly at most 1 active target selected), or `None` if all vetoed.
    pub selected_goal_id: Option<String>,
    /// Workspace of the winning goal, if any.
    pub selected_workspace_id: Option<String>,
    /// All evaluated candidates ordered deterministically: eligible descending by utility
    /// (tie-broken by `goal_id`), followed by vetoed candidates sorted by `goal_id`.
    pub ranked: Vec<CandidateEvaluation>,
}

/// Pure-Rust, zero-ambient-authority cross-workspace / multi-wizard portfolio scheduler.
///
/// Enforces hard safety vetoes before utility scoring, preserves failed-attempt cooldown
/// fairness, and selects strictly at most 1 active target under the single-lease invariant.
pub struct WorkspacePortfolioScheduler;

impl WorkspacePortfolioScheduler {
    /// Evaluates all candidates deterministically against `ctx`.
    pub fn evaluate(
        candidates: &[PortfolioCandidate],
        ctx: &PortfolioEvalContext,
    ) -> PortfolioEvalResult {
        let mut eligible: Vec<CandidateEvaluation> = Vec::new();
        let mut vetoed: Vec<CandidateEvaluation> = Vec::new();

        for cand in candidates {
            if let Some(reason) = Self::check_hard_vetoes(cand, ctx) {
                vetoed.push(CandidateEvaluation {
                    goal_id: cand.goal.goal_id.clone(),
                    workspace_id: cand.goal.workspace_id.clone(),
                    vetoed_by: Some(reason),
                    utility_score: None,
                    breakdown: None,
                });
                continue;
            }

            let raw_cost_sum =
                cand.time_cost + cand.energy_cost + cand.risk_cost + cand.uncertainty_cost;
            let clamped_denominator = raw_cost_sum.max(MIN_UTILITY_DENOMINATOR);
            let value_per_cost = cand.value / clamped_denominator;
            let total_utility =
                value_per_cost + cand.deadline_bonus + cand.cooldown_readiness_bonus;

            if !total_utility.is_finite() {
                vetoed.push(CandidateEvaluation {
                    goal_id: cand.goal.goal_id.clone(),
                    workspace_id: cand.goal.workspace_id.clone(),
                    vetoed_by: Some(VetoReason::NonFiniteUtilityInput),
                    utility_score: None,
                    breakdown: None,
                });
                continue;
            }

            eligible.push(CandidateEvaluation {
                goal_id: cand.goal.goal_id.clone(),
                workspace_id: cand.goal.workspace_id.clone(),
                vetoed_by: None,
                utility_score: Some(total_utility),
                breakdown: Some(UtilityBreakdown {
                    value: cand.value,
                    raw_cost_sum,
                    clamped_denominator,
                    value_per_cost,
                    deadline_bonus: cand.deadline_bonus,
                    cooldown_readiness_bonus: cand.cooldown_readiness_bonus,
                    total_utility,
                }),
            });
        }

        // Deterministic sort: highest utility first, tie-broken lexicographically by goal_id.
        eligible.sort_by(|a, b| {
            let ua = a.utility_score.unwrap_or(f64::NEG_INFINITY);
            let ub = b.utility_score.unwrap_or(f64::NEG_INFINITY);
            ub.total_cmp(&ua).then_with(|| a.goal_id.cmp(&b.goal_id))
        });
        vetoed.sort_by(|a, b| a.goal_id.cmp(&b.goal_id));

        let (selected_goal_id, selected_workspace_id) = eligible
            .first()
            .map(|top| (Some(top.goal_id.clone()), Some(top.workspace_id.clone())))
            .unwrap_or((None, None));

        eligible.extend(vetoed);
        PortfolioEvalResult {
            selected_goal_id,
            selected_workspace_id,
            ranked: eligible,
        }
    }

    fn check_hard_vetoes(
        cand: &PortfolioCandidate,
        ctx: &PortfolioEvalContext,
    ) -> Option<VetoReason> {
        if ctx.safety_veto_active {
            return Some(VetoReason::SafetyFloorActive);
        }
        if ctx.recovery_hold_active {
            return Some(VetoReason::RecoveryHoldActive);
        }
        if let Some(active_owner) = ctx.active_lease_owner.as_deref() {
            if active_owner != cand.goal.workspace_id && active_owner != cand.goal.goal_id {
                return Some(VetoReason::LeaseConflict);
            }
        }
        if cand.goal.is_custom_unverified {
            return Some(VetoReason::UnverifiedCustomGoal);
        }
        if cand.goal.constraints.require_exact_identity && cand.goal.has_mutating_steps() {
            let verified = cand
                .goal
                .exact_identity
                .as_ref()
                .map(|id| id.verified && id.workspace_id == cand.goal.workspace_id)
                .unwrap_or(false);
            if !verified {
                return Some(VetoReason::UnverifiedExactIdentity);
            }
        }
        // Cooldown fairness invariant: ONLY `last_verified_success_ms` consumes cooldown.
        // `last_failed_attempt_ms` is intentionally ignored for cooldown consumption.
        if let Some(last_ok_ms) = cand.last_verified_success_ms {
            let ready_at = last_ok_ms.saturating_add(cand.goal.budget.cooldown_ms);
            if ctx.now_ms < ready_at {
                return Some(VetoReason::CooldownActive);
            }
        }
        let non_negative_finite = |x: f64| x.is_finite() && x >= 0.0;
        if !cand.value.is_finite()
            || !non_negative_finite(cand.time_cost)
            || !non_negative_finite(cand.energy_cost)
            || !non_negative_finite(cand.risk_cost)
            || !non_negative_finite(cand.uncertainty_cost)
            || !non_negative_finite(cand.deadline_bonus)
            || !non_negative_finite(cand.cooldown_readiness_bonus)
        {
            return Some(VetoReason::NonFiniteUtilityInput);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sample_budget(cooldown_ms: u64) -> GoalBudget {
        GoalBudget {
            max_duration_ms: 120_000,
            max_attempts: 3,
            max_energy_cost: 50.0,
            cooldown_ms,
        }
    }

    fn sample_evidence_gate() -> EvidenceGate {
        EvidenceGate {
            require_replay_verification: true,
            min_postcondition_confidence: 0.85,
            require_receipt_chain: true,
        }
    }

    fn sample_w101_goal(
        goal_id: &str,
        entity_id: &str,
        verified_identity: bool,
        cap_id: &str,
    ) -> UniversalGoal {
        UniversalGoal {
            goal_id: goal_id.into(),
            workspace_id: "w101".into(),
            scope: GoalScope::Activity,
            verb_steps: vec![
                CapabilityStep {
                    verb: CapabilityVerb::Observe,
                    adapter_capability_id: "w101.observe_hud".into(),
                    target_label: Some("energy_bar".into()),
                },
                CapabilityStep {
                    verb: CapabilityVerb::Manipulate,
                    adapter_capability_id: cap_id.into(),
                    target_label: Some("stacked_69_plot".into()),
                },
                CapabilityStep {
                    verb: CapabilityVerb::Verify,
                    adapter_capability_id: "w101.verify_garden_needs".into(),
                    target_label: None,
                },
            ],
            exact_identity: Some(ExactIdentityRef {
                workspace_id: "w101".into(),
                entity_id: entity_id.into(),
                display_name: "Fire Wizard 170".into(),
                observed_epoch_ms: 10_000,
                verified: verified_identity,
            }),
            target_predicates: vec!["garden_needs_cleared".into()],
            constraints: GoalConstraints {
                forbidden_actions: vec!["crown_shop_purchase".into()],
                locked_inventory_tags: vec!["locked_gear".into()],
                require_exact_identity: true,
                require_verified_postcondition: true,
            },
            budget: sample_budget(60_000),
            evidence_gate: sample_evidence_gate(),
            priority_weight: 1.0,
            is_custom_unverified: false,
        }
    }

    #[test]
    fn w101_portfolio_enforces_identity_cooldown_fairness_and_safety_vetoes() {
        // Wizard A: verified identity, had a FAILED attempt 5s ago -> MUST NOT be on cooldown.
        let wiz_a = PortfolioCandidate {
            goal: sample_w101_goal("w101.garden.wiz_a", "wiz_a", true, "w101.cast_garden_aoe"),
            soft_profile: Some(SoftProfile {
                profile_id: "wiz_a_soft".into(),
                workspace_id: "w101".into(),
                tags: vec!["stacked_garden".into()],
                estimated_energy: 180.0,
                preferred_loadout: Some("energy_gear".into()),
                historical_success_rate: 0.96,
            }),
            value: 100.0,
            time_cost: 2.0,
            energy_cost: 1.0,
            risk_cost: 0.5,
            uncertainty_cost: 0.5,
            deadline_bonus: 5.0,
            cooldown_readiness_bonus: 2.0,
            last_verified_success_ms: None,
            last_failed_attempt_ms: Some(95_000),
        };

        // Wizard B: verified identity, had a VERIFIED SUCCESS 10s ago -> MUST be on cooldown.
        let wiz_b = PortfolioCandidate {
            goal: sample_w101_goal("w101.garden.wiz_b", "wiz_b", true, "w101.cast_garden_aoe"),
            soft_profile: None,
            value: 500.0,
            time_cost: 1.0,
            energy_cost: 1.0,
            risk_cost: 0.0,
            uncertainty_cost: 0.0,
            deadline_bonus: 10.0,
            cooldown_readiness_bonus: 0.0,
            last_verified_success_ms: Some(90_000),
            last_failed_attempt_ms: None,
        };

        // Wizard C: soft profile present, but ExactIdentityRef is UNVERIFIED -> MUST be vetoed.
        let wiz_c = PortfolioCandidate {
            goal: sample_w101_goal("w101.gear.wiz_c", "wiz_c", false, "w101.bank_transfer"),
            soft_profile: Some(SoftProfile {
                profile_id: "wiz_c_soft".into(),
                workspace_id: "w101".into(),
                tags: vec!["shared_bank".into()],
                estimated_energy: 250.0,
                preferred_loadout: None,
                historical_success_rate: 0.99,
            }),
            value: 999.0,
            time_cost: 1.0,
            energy_cost: 0.0,
            risk_cost: 0.0,
            uncertainty_cost: 0.0,
            deadline_bonus: 0.0,
            cooldown_readiness_bonus: 0.0,
            last_verified_success_ms: None,
            last_failed_attempt_ms: None,
        };

        let ctx = PortfolioEvalContext {
            now_ms: 100_000,
            active_lease_owner: None,
            safety_veto_active: false,
            recovery_hold_active: false,
        };
        let res = WorkspacePortfolioScheduler::evaluate(&[wiz_a.clone(), wiz_b, wiz_c], &ctx);
        assert_eq!(res.selected_goal_id.as_deref(), Some("w101.garden.wiz_a"));
        assert_eq!(res.selected_workspace_id.as_deref(), Some("w101"));

        let b_eval = res
            .ranked
            .iter()
            .find(|r| r.goal_id == "w101.garden.wiz_b")
            .unwrap();
        assert_eq!(b_eval.vetoed_by, Some(VetoReason::CooldownActive));

        let c_eval = res
            .ranked
            .iter()
            .find(|r| r.goal_id == "w101.gear.wiz_c")
            .unwrap();
        assert_eq!(c_eval.vetoed_by, Some(VetoReason::UnverifiedExactIdentity));

        // Hard safety veto (e.g., Crown Shop prompt) MUST preempt even the valid winner.
        let veto_ctx = PortfolioEvalContext {
            safety_veto_active: true,
            ..ctx
        };
        let veto_res = WorkspacePortfolioScheduler::evaluate(&[wiz_a], &veto_ctx);
        assert!(veto_res.selected_goal_id.is_none());
        assert_eq!(
            veto_res.ranked[0].vetoed_by,
            Some(VetoReason::SafetyFloorActive)
        );
    }

    #[test]
    fn minecraft_redstone_wheat_farm_build_spec_validates_and_rejects_unbound() {
        let spec = BuildSpec {
            spec_id: "mc.redstone_wheat_farm.v1".into(),
            schema_version: BUILD_SPEC_SCHEMA_VERSION,
            workspace_id: "minecraft".into(),
            title: "Semi-Automatic Redstone Wheat Farm".into(),
            materials: vec![
                MaterialRequirement {
                    item_id: "minecraft:redstone".into(),
                    quantity: 32,
                },
                MaterialRequirement {
                    item_id: "minecraft:dispenser".into(),
                    quantity: 4,
                },
                MaterialRequirement {
                    item_id: "minecraft:wheat_seeds".into(),
                    quantity: 64,
                },
            ],
            tools: vec!["iron_hoe".into(), "water_bucket".into()],
            phases: vec![
                BuildPhase {
                    phase_id: "site_prep".into(),
                    description: "Clear and level 9x9 farm plot".into(),
                    steps: vec![
                        CapabilityStep {
                            verb: CapabilityVerb::Observe,
                            adapter_capability_id: "mc.scan_terrain".into(),
                            target_label: Some("plot_9x9".into()),
                        },
                        CapabilityStep {
                            verb: CapabilityVerb::PrepareSite,
                            adapter_capability_id: "mc.clear_and_level".into(),
                            target_label: Some("plot_9x9".into()),
                        },
                    ],
                    postconditions: vec!["plot_level_9x9".into()],
                },
                BuildPhase {
                    phase_id: "redstone_wiring".into(),
                    description: "Place dispensers, lever, and redstone dust".into(),
                    steps: vec![
                        CapabilityStep {
                            verb: CapabilityVerb::Manipulate,
                            adapter_capability_id: "mc.place_block".into(),
                            target_label: Some("dispenser_row".into()),
                        },
                        CapabilityStep {
                            verb: CapabilityVerb::Verify,
                            adapter_capability_id: "mc.verify_water_flush".into(),
                            target_label: None,
                        },
                    ],
                    postconditions: vec!["water_flush_verified".into()],
                },
            ],
            acceptance_predicates: vec!["wheat_planted".into(), "water_flush_verified".into()],
            failure_modes: vec![BuildFailureMode {
                trigger_predicate: "hostile_mob_near".into(),
                recovery_verb: CapabilityVerb::Secure,
                rationale: "Neutralize or retreat from nearby hostile mobs before resuming".into(),
            }],
        };

        let bound = vec![
            "mc.scan_terrain".to_string(),
            "mc.clear_and_level".to_string(),
            "mc.place_block".to_string(),
            "mc.verify_water_flush".to_string(),
        ];
        let ok_report = spec.validate(&bound);
        assert!(ok_report.ok);
        assert_eq!(ok_report.total_steps, 4);
        assert_eq!(ok_report.mutating_steps, 2);

        // Missing capability must fail closed.
        let incomplete_bound = vec!["mc.scan_terrain".to_string()];
        let err_report = spec.validate(&incomplete_bound);
        assert!(!err_report.ok);
        assert!(!err_report.errors.is_empty());
    }

    #[test]
    fn dodge_survival_goal_and_custom_fail_closed_invariants() {
        let mut dodge_goal = UniversalGoal {
            goal_id: "dodge.survive_30s".into(),
            workspace_id: "dodge".into(),
            scope: GoalScope::Activity,
            verb_steps: vec![
                CapabilityStep {
                    verb: CapabilityVerb::Observe,
                    adapter_capability_id: "dodge.read_hazards".into(),
                    target_label: None,
                },
                CapabilityStep {
                    verb: CapabilityVerb::Navigate,
                    adapter_capability_id: "dodge.steer_safe_lane".into(),
                    target_label: None,
                },
            ],
            exact_identity: Some(ExactIdentityRef {
                workspace_id: "dodge".into(),
                entity_id: "player_avatar".into(),
                display_name: "Dodge Player".into(),
                observed_epoch_ms: 500,
                verified: true,
            }),
            target_predicates: vec!["survived_30s".into()],
            constraints: GoalConstraints {
                forbidden_actions: vec![],
                locked_inventory_tags: vec![],
                require_exact_identity: true,
                require_verified_postcondition: true,
            },
            budget: sample_budget(0),
            evidence_gate: sample_evidence_gate(),
            priority_weight: 1.0,
            is_custom_unverified: false,
        };

        let bound = vec![
            "dodge.read_hazards".to_string(),
            "dodge.steer_safe_lane".to_string(),
        ];
        assert_eq!(dodge_goal.validate(&bound), Ok(()));

        // Flipping to unverified Custom must fail closed in both validate() and scheduler.
        dodge_goal.is_custom_unverified = true;
        assert_eq!(
            dodge_goal.validate(&bound),
            Err(GoalValidationError::UnverifiedCustomGoal)
        );

        let cand = PortfolioCandidate {
            goal: dodge_goal,
            soft_profile: None,
            value: 50.0,
            time_cost: 0.0,
            energy_cost: 0.0,
            risk_cost: 0.0,
            uncertainty_cost: 0.0,
            deadline_bonus: 0.0,
            cooldown_readiness_bonus: 0.0,
            last_verified_success_ms: None,
            last_failed_attempt_ms: None,
        };
        let res = WorkspacePortfolioScheduler::evaluate(
            &[cand],
            &PortfolioEvalContext {
                now_ms: 1_000,
                active_lease_owner: None,
                safety_veto_active: false,
                recovery_hold_active: false,
            },
        );
        assert!(res.selected_goal_id.is_none());
        assert_eq!(
            res.ranked[0].vetoed_by,
            Some(VetoReason::UnverifiedCustomGoal)
        );
    }

    #[test]
    fn lease_conflict_and_zero_cost_denominator_clamping() {
        let goal = sample_w101_goal("w101.potion_refill", "wiz_a", true, "w101.play_minigame");
        let cand = PortfolioCandidate {
            goal,
            soft_profile: None,
            value: 10.0,
            time_cost: 0.0,
            energy_cost: 0.0,
            risk_cost: 0.0,
            uncertainty_cost: 0.0,
            deadline_bonus: 0.0,
            cooldown_readiness_bonus: 0.0,
            last_verified_success_ms: None,
            last_failed_attempt_ms: None,
        };

        // Active lease owned by "minecraft" blocks "w101".
        let conflict = WorkspacePortfolioScheduler::evaluate(
            &[cand.clone()],
            &PortfolioEvalContext {
                now_ms: 5_000,
                active_lease_owner: Some("minecraft".into()),
                safety_veto_active: false,
                recovery_hold_active: false,
            },
        );
        assert!(conflict.selected_goal_id.is_none());
        assert_eq!(
            conflict.ranked[0].vetoed_by,
            Some(VetoReason::LeaseConflict)
        );

        // Zero cost sum clamps cleanly to MIN_UTILITY_DENOMINATOR instead of Inf/NaN.
        let ok = WorkspacePortfolioScheduler::evaluate(
            &[cand],
            &PortfolioEvalContext {
                now_ms: 5_000,
                active_lease_owner: Some("w101".into()),
                safety_veto_active: false,
                recovery_hold_active: false,
            },
        );
        assert_eq!(ok.selected_goal_id.as_deref(), Some("w101.potion_refill"));
        let bd = ok.ranked[0].breakdown.as_ref().unwrap();
        assert_eq!(bd.clamped_denominator, MIN_UTILITY_DENOMINATOR);
        assert!((bd.total_utility - 10_000.0).abs() < 1e-6);
    }
}
