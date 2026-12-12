#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `mc_achievement_ops`: Offline Minecraft achievement-to-envelope compiler, extended-run
//! milestone session runner, calibration tuner, and held-out reward verifier
//! (`PROP-MC-ACHIEVEMENT-OPERATIONS-01`, Slices A–D).
//!
//! # Safety & Authority Boundaries
//! - **Facts != Authority != Actions:** Advancement toasts and reward deltas are passive facts.
//!   Compiled envelopes are proposals routed under a single lease (`UserInputLease`), never a
//!   second scheduler or direct OS input sender.
//! - **Keep-out enforcement:** `overwrite_save`, `delete_world`, `modify_game_files`,
//!   `install_mod`, `crown_purchase`, and `volume_change` fail closed at compile time.
//! - **Strict Calibration / Holdout Split:** [`tune_and_verify_holdout`] passes only
//!   `CorpusSplit::Calibration` entries to the threshold tuner and grades `CorpusSplit::HeldOut`
//!   entries read-only, staging tuned thresholds into a digest-bound [`CandidatePatchSet`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};
use maelstrom_core::operation_envelope::{
    FactPrecondition, OperationEnvelopeV1, TypedFunctionRequest, OPERATION_ENVELOPE_SCHEMA_V1,
};
use maelstrom_core::replay_scorecard::{
    score_replay_report_json, ReplayScorecardResult, ReplayScorecardThresholds,
    REPLAY_SCORECARD_SCHEMA_VERSION,
};
use maelstrom_core::universal_goal::{
    CapabilityStep, CapabilityVerb, EvidenceGate, ExactIdentityRef, GoalBudget, GoalConstraints,
    GoalScope, UniversalGoal,
};
use maelstrom_core::virtual_patch::{
    sha256_hex, CandidateHunkSpec, CandidatePatchSet, PatchProvenance,
};
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.mc.achievement-operations",
        inputs: &["achievement-corpus-json", "exact-identity"],
        outputs: &[
            "universal-goal",
            "operation-envelopes",
            "candidate-patch-set",
            "holdout-scorecard",
        ],
        subscribes: &[
            DataTopic::Intent,
            DataTopic::Knowledge,
            DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[
        "core.goals.universal-ir",
        "core.operation.admissibility",
        "core.score.replay-report",
    ],
};

/// Canonical schema version for `workspaces/minecraft-achievements/corpus_manifest.json`.
pub const MC_ACHIEVEMENT_CORPUS_SCHEMA_V1: u32 = 1;

/// Authoritative keep-out actions that must never appear in an achievement step or intent.
pub const AUTHORITATIVE_KEEP_OUT_ACTIONS: &[&str] = &[
    "overwrite_save",
    "delete_world",
    "modify_game_files",
    "install_mod",
    "crown_purchase",
    "volume_change",
];

/// Dataset split tag preventing held-out leakage into parameter tuning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorpusSplit {
    /// Entry visible to the offline threshold/dwell tuner.
    Calibration,
    /// Held-out verification entry never visible to the tuner.
    HeldOut,
}

/// Independent reward and advancement-toast postcondition specification for one achievement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AchievementRewardSpec {
    /// Text fact key carrying the advancement banner (`"hud.prompt_text"`).
    pub toast_fact_id: String,
    /// Required advancement substring (`"Stone Age"`).
    pub expected_toast_substring: String,
    /// Scalar ratio fact key proving an independent reward delta (`"reward.cobblestone_delta"`).
    pub reward_ratio_fact_id: String,
    /// Minimum positive reward delta required (`> 0.0` and `<= 1.0`).
    pub min_reward_ratio: f64,
}

/// One authored step inside an [`AchievementRecipe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementStepSpec {
    /// Stable step identifier within the recipe.
    pub step_id: String,
    /// Frozen 12-verb capability name (`"Observe"`, `"Navigate"`, `"Manipulate"`, `"Verify"`, etc.).
    pub verb: String,
    /// Concrete adapter capability ID in `games/minecraft/manifest.json`.
    pub adapter_capability_id: String,
    /// Semantic intent routed inside [`TypedFunctionRequest`].
    pub intent: String,
    /// Per-step execution budget in milliseconds (`> 0`).
    pub budget_ms: u64,
    /// Optional target affordance or HUD label.
    #[serde(default)]
    pub target_label: Option<String>,
}

/// Declarative vanilla-datapack achievement recipe compiled by [`compile_achievement_to_envelopes`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AchievementRecipe {
    /// Stable Maelstrom achievement identifier (`"mc.story.mine_stone"`).
    pub achievement_id: String,
    /// Vanilla datapack advancement key (`"minecraft:story/mine_stone"`).
    pub advancement_key: String,
    /// Human-readable title (`"Stone Age"`).
    pub title: String,
    /// Relative scheduling priority weight (`>= 0.0`, finite).
    pub priority_weight: f64,
    /// Maximum total runtime across all steps in milliseconds.
    pub total_budget_ms: u64,
    /// Maximum budget permitted for any single step in milliseconds.
    pub max_step_budget_ms: u64,
    /// Cooldown window applied only after verified completion.
    pub cooldown_ms: u64,
    /// Ordered steps leading to the advancement reward.
    pub steps: Vec<AchievementStepSpec>,
    /// Independent terminal reward specification.
    pub reward: AchievementRewardSpec,
}

/// One disposable world/seed/datapack corpus entry in `corpus_manifest.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AchievementCorpusEntry {
    /// Unique corpus row identifier.
    pub entry_id: String,
    /// Deterministic world seed.
    pub world_seed: u64,
    /// Target `AchievementRecipe::achievement_id`.
    pub achievement_id: String,
    /// Lowercase/uppercase 64-hex SHA-256 of the disposable datapack archive/JSON.
    pub datapack_sha256: String,
    /// Provenance string naming the disposable generator/pack version.
    pub provenance: String,
    /// Calibration vs. held-out split assignment.
    pub split: CorpusSplit,
    /// Observed advancement-toast contrast ratio (`[0.0, 1.0]`).
    pub observed_toast_contrast: f64,
    /// Observed HUD toast text at completion.
    pub observed_toast_text: String,
    /// Achievement ID associated with the observed reward delta.
    pub observed_reward_achievement_id: String,
    /// Observed scalar reward delta (`[0.0, 1.0]`).
    pub observed_reward_ratio: f64,
    /// Monotonic timestamp (ms) when the reward observation was captured.
    pub reward_captured_at_ms: u64,
    /// Monotonic timestamp (ms) when the achievement decision window started.
    pub decision_started_at_ms: u64,
    /// True if the advancement toast was a duplicate replay from a prior completion.
    pub duplicate_toast: bool,
}

/// Top-level disposable achievement workspace corpus manifest (`Slice A`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AchievementCorpusManifest {
    /// Schema version (must equal [`MC_ACHIEVEMENT_CORPUS_SCHEMA_V1`]).
    pub schema_version: u32,
    /// Target game workspace slug (`"minecraft"`).
    pub workspace_id: String,
    /// Pinned 64-hex SHA-256 fingerprint of the target executable (`"auto"` is rejected).
    pub pinned_build_sha256: String,
    /// Declared keep-out action tokens.
    pub keep_out_actions: Vec<String>,
    /// Authored achievement recipes.
    pub recipes: Vec<AchievementRecipe>,
    /// Calibration and held-out world/seed entries.
    pub entries: Vec<AchievementCorpusEntry>,
}

/// Fail-closed validation and compilation reason codes (`Slices A & B`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum AchievementCompileError {
    /// Unsupported `schema_version` on the corpus manifest.
    UnsupportedSchemaVersion {
        /// Actual version encountered.
        actual: u32,
    },
    /// Build fingerprint is `"auto"`, empty, or not a 64-character hex SHA-256 digest.
    UnpinnedBuildFingerprint {
        /// Rejected fingerprint value.
        fingerprint: String,
    },
    /// Corpus entry is missing a valid 64-hex SHA-256, provenance, or has duplicate IDs/seeds across splits.
    InvalidCorpusEntry {
        /// Offending entry identifier.
        entry_id: String,
        /// Exact failure detail.
        reason: String,
    },
    /// Corpus is missing either calibration or held-out entries.
    MissingCorpusSplit {
        /// Name of the empty split.
        missing_split: &'static str,
    },
    /// Mutating achievement steps lack a freshly verified [`ExactIdentityRef`].
    UnverifiedTargetIdentity,
    /// Step verb is not one of the frozen 12 [`CapabilityVerb`]s.
    UnknownCapabilityVerb {
        /// Step identifier.
        step_id: String,
        /// Unrecognized verb string.
        verb: String,
    },
    /// Step references an adapter capability not bound in the pack manifest.
    UnboundAdapterCapability {
        /// Step identifier.
        step_id: String,
        /// Unbound capability name.
        capability_id: String,
    },
    /// Step or intent touches an authoritative `keep_out` action (`overwrite_save`, etc.).
    ForbiddenKeepOutAction {
        /// Step identifier.
        step_id: String,
        /// Forbidden token matched.
        token: String,
    },
    /// Recipe lacks a valid advancement toast substring or positive independent reward fact.
    MissingRewardFact {
        /// Achievement identifier.
        achievement_id: String,
        /// Exact missing field reason.
        reason: String,
    },
    /// Step budget is zero, exceeds `max_step_budget_ms`, or total exceeds `total_budget_ms`.
    StepBudgetExceeded {
        /// Achievement identifier.
        achievement_id: String,
        /// Step identifier (or `"total"`).
        step_id: String,
        /// Requested budget in ms.
        requested_ms: u64,
        /// Maximum allowed budget in ms.
        limit_ms: u64,
    },
    /// Underlying `UniversalGoal` or `OperationEnvelopeV1` validation failed.
    ContractValidationFailed {
        /// Detailed validation message.
        reason: String,
    },
}

/// Output of [`compile_achievement_to_envelopes`] (`Slice B`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledAchievementChain {
    /// Achievement identifier.
    pub achievement_id: String,
    /// Validated `UniversalGoal` representation.
    pub goal: UniversalGoal,
    /// Ordered `OperationEnvelopeV1<TypedFunctionRequest>` steps including terminal reward check.
    pub envelopes: Vec<OperationEnvelopeV1<TypedFunctionRequest>>,
}

fn is_sha256_hex64(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_capability_verb(raw: &str) -> Option<CapabilityVerb> {
    match raw.trim() {
        "Observe" => Some(CapabilityVerb::Observe),
        "Navigate" => Some(CapabilityVerb::Navigate),
        "Acquire" => Some(CapabilityVerb::Acquire),
        "PrepareTool" => Some(CapabilityVerb::PrepareTool),
        "PrepareSite" => Some(CapabilityVerb::PrepareSite),
        "Secure" => Some(CapabilityVerb::Secure),
        "Manipulate" => Some(CapabilityVerb::Manipulate),
        "Communicate" => Some(CapabilityVerb::Communicate),
        "Wait" => Some(CapabilityVerb::Wait),
        "Verify" => Some(CapabilityVerb::Verify),
        "Record" => Some(CapabilityVerb::Record),
        "Escalate" => Some(CapabilityVerb::Escalate),
        _ => None,
    }
}

/// Loads and validates an [`AchievementCorpusManifest`] from disk (`Slice A`).
pub fn load_and_validate_corpus_file(path: &Path) -> Result<AchievementCorpusManifest, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let manifest: AchievementCorpusManifest =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    validate_corpus_manifest(&manifest).map_err(|e| format!("{e:?}"))?;
    Ok(manifest)
}

/// Validates every corpus hash, provenance string, keep-out requirement, and split boundary (`Slice A`).
pub fn validate_corpus_manifest(
    manifest: &AchievementCorpusManifest,
) -> Result<(), AchievementCompileError> {
    if manifest.schema_version != MC_ACHIEVEMENT_CORPUS_SCHEMA_V1 {
        return Err(AchievementCompileError::UnsupportedSchemaVersion {
            actual: manifest.schema_version,
        });
    }
    if !is_sha256_hex64(&manifest.pinned_build_sha256) {
        return Err(AchievementCompileError::UnpinnedBuildFingerprint {
            fingerprint: manifest.pinned_build_sha256.clone(),
        });
    }
    for required_keep_out in AUTHORITATIVE_KEEP_OUT_ACTIONS {
        if !manifest
            .keep_out_actions
            .iter()
            .any(|k| k.eq_ignore_ascii_case(required_keep_out))
        {
            return Err(AchievementCompileError::InvalidCorpusEntry {
                entry_id: "manifest.keep_out_actions".to_string(),
                reason: format!("missing authoritative keep_out '{required_keep_out}'"),
            });
        }
    }
    let recipe_ids: BTreeSet<&str> = manifest
        .recipes
        .iter()
        .map(|r| r.achievement_id.as_str())
        .collect();
    if recipe_ids.is_empty() || recipe_ids.len() != manifest.recipes.len() {
        return Err(AchievementCompileError::InvalidCorpusEntry {
            entry_id: "manifest.recipes".to_string(),
            reason: "recipes must be non-empty with unique achievement_id values".to_string(),
        });
    }

    let mut seen_entry_ids = BTreeSet::new();
    let mut cal_seeds = BTreeSet::new();
    let mut holdout_seeds = BTreeSet::new();
    let mut cal_count = 0usize;
    let mut holdout_count = 0usize;

    for entry in &manifest.entries {
        if entry.entry_id.trim().is_empty() || !seen_entry_ids.insert(entry.entry_id.as_str()) {
            return Err(AchievementCompileError::InvalidCorpusEntry {
                entry_id: entry.entry_id.clone(),
                reason: "duplicate or empty entry_id".to_string(),
            });
        }
        if !is_sha256_hex64(&entry.datapack_sha256) {
            return Err(AchievementCompileError::InvalidCorpusEntry {
                entry_id: entry.entry_id.clone(),
                reason: "datapack_sha256 must be a 64-character hex SHA-256".to_string(),
            });
        }
        if entry.provenance.trim().is_empty() {
            return Err(AchievementCompileError::InvalidCorpusEntry {
                entry_id: entry.entry_id.clone(),
                reason: "provenance must be non-empty".to_string(),
            });
        }
        if !recipe_ids.contains(entry.achievement_id.as_str()) {
            return Err(AchievementCompileError::InvalidCorpusEntry {
                entry_id: entry.entry_id.clone(),
                reason: format!("unknown recipe '{}'", entry.achievement_id),
            });
        }
        match entry.split {
            CorpusSplit::Calibration => {
                cal_count += 1;
                cal_seeds.insert(entry.world_seed);
            }
            CorpusSplit::HeldOut => {
                holdout_count += 1;
                holdout_seeds.insert(entry.world_seed);
            }
        }
    }

    if cal_count == 0 {
        return Err(AchievementCompileError::MissingCorpusSplit {
            missing_split: "calibration",
        });
    }
    if holdout_count == 0 {
        return Err(AchievementCompileError::MissingCorpusSplit {
            missing_split: "held_out",
        });
    }
    if let Some(leaked_seed) = cal_seeds.intersection(&holdout_seeds).next().copied() {
        return Err(AchievementCompileError::InvalidCorpusEntry {
            entry_id: format!("seed:{leaked_seed}"),
            reason: "world_seed appears in both calibration and held_out splits".to_string(),
        });
    }
    Ok(())
}

/// Compiles one [`AchievementRecipe`] into a validated [`UniversalGoal`] and bounded
/// [`OperationEnvelopeV1<TypedFunctionRequest>`] chain (`Slice B`).
pub fn compile_achievement_to_envelopes(
    recipe: &AchievementRecipe,
    workspace_id: &str,
    pinned_build_sha256: &str,
    exact_identity: Option<&ExactIdentityRef>,
    bound_capabilities: &[String],
    session_correlation_id: &str,
) -> Result<CompiledAchievementChain, AchievementCompileError> {
    if !is_sha256_hex64(pinned_build_sha256) {
        return Err(AchievementCompileError::UnpinnedBuildFingerprint {
            fingerprint: pinned_build_sha256.to_string(),
        });
    }
    if recipe.steps.is_empty() {
        return Err(AchievementCompileError::ContractValidationFailed {
            reason: "achievement recipe must contain at least one step".to_string(),
        });
    }
    if recipe.reward.toast_fact_id.trim().is_empty()
        || recipe.reward.expected_toast_substring.trim().is_empty()
        || recipe.reward.reward_ratio_fact_id.trim().is_empty()
        || !recipe.reward.min_reward_ratio.is_finite()
        || recipe.reward.min_reward_ratio <= 0.0
        || recipe.reward.min_reward_ratio > 1.0
    {
        return Err(AchievementCompileError::MissingRewardFact {
            achievement_id: recipe.achievement_id.clone(),
            reason: "toast_fact_id, expected_toast_substring, and finite min_reward_ratio in (0, 1] are required".to_string(),
        });
    }

    let mut capability_steps = Vec::with_capacity(recipe.steps.len());
    let mut envelopes = Vec::with_capacity(recipe.steps.len());
    let mut cumulative_budget_ms = 0u64;
    let mut prev_idempotency_key: Option<String> = None;

    for (idx, step) in recipe.steps.iter().enumerate() {
        for forbidden in AUTHORITATIVE_KEEP_OUT_ACTIONS {
            let lower_intent = step.intent.to_ascii_lowercase();
            let lower_cap = step.adapter_capability_id.to_ascii_lowercase();
            let lower_label = step
                .target_label
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            if lower_intent.contains(forbidden)
                || lower_cap.contains(forbidden)
                || lower_label.contains(forbidden)
            {
                return Err(AchievementCompileError::ForbiddenKeepOutAction {
                    step_id: step.step_id.clone(),
                    token: (*forbidden).to_string(),
                });
            }
        }

        let verb = parse_capability_verb(&step.verb).ok_or_else(|| {
            AchievementCompileError::UnknownCapabilityVerb {
                step_id: step.step_id.clone(),
                verb: step.verb.clone(),
            }
        })?;

        if !bound_capabilities
            .iter()
            .any(|b| b == step.adapter_capability_id.trim())
        {
            return Err(AchievementCompileError::UnboundAdapterCapability {
                step_id: step.step_id.clone(),
                capability_id: step.adapter_capability_id.clone(),
            });
        }

        if step.budget_ms == 0 || step.budget_ms > recipe.max_step_budget_ms {
            return Err(AchievementCompileError::StepBudgetExceeded {
                achievement_id: recipe.achievement_id.clone(),
                step_id: step.step_id.clone(),
                requested_ms: step.budget_ms,
                limit_ms: recipe.max_step_budget_ms,
            });
        }
        cumulative_budget_ms = cumulative_budget_ms.saturating_add(step.budget_ms);
        if cumulative_budget_ms > recipe.total_budget_ms {
            return Err(AchievementCompileError::StepBudgetExceeded {
                achievement_id: recipe.achievement_id.clone(),
                step_id: "total".to_string(),
                requested_ms: cumulative_budget_ms,
                limit_ms: recipe.total_budget_ms,
            });
        }

        capability_steps.push(CapabilityStep {
            verb,
            adapter_capability_id: step.adapter_capability_id.clone(),
            target_label: step.target_label.clone(),
        });

        let is_terminal = idx + 1 == recipe.steps.len();
        let mut preconditions = vec![
            FactPrecondition::TextContains {
                fact_id: "client.pinned_build_sha256".to_string(),
                needle: pinned_build_sha256.to_ascii_lowercase(),
            },
            FactPrecondition::RatioAtLeast {
                fact_id: "frame.freshness_ratio".to_string(),
                min: 0.80,
            },
            FactPrecondition::RatioAtLeast {
                fact_id: "vital.health_ratio".to_string(),
                min: 0.25,
            },
        ];
        if is_terminal {
            preconditions.push(FactPrecondition::TextContains {
                fact_id: recipe.reward.toast_fact_id.clone(),
                needle: recipe.reward.expected_toast_substring.clone(),
            });
        }

        let postcondition = if is_terminal {
            FactPrecondition::RatioAtLeast {
                fact_id: recipe.reward.reward_ratio_fact_id.clone(),
                min: recipe.reward.min_reward_ratio,
            }
        } else {
            FactPrecondition::RatioAtLeast {
                fact_id: "frame.freshness_ratio".to_string(),
                min: 0.80,
            }
        };

        let mut params = BTreeMap::new();
        params.insert("achievement_id".to_string(), recipe.achievement_id.clone());
        params.insert(
            "advancement_key".to_string(),
            recipe.advancement_key.clone(),
        );
        params.insert("step_id".to_string(), step.step_id.clone());
        params.insert(
            "pinned_build_sha256".to_string(),
            pinned_build_sha256.to_ascii_lowercase(),
        );
        if let Some(lbl) = &step.target_label {
            params.insert("target_label".to_string(), lbl.clone());
        }

        let req = TypedFunctionRequest {
            intent: step.intent.clone(),
            params,
            preconditions,
            postcondition,
            budget_ms: step.budget_ms,
        };
        req.validate()
            .map_err(|reason| AchievementCompileError::ContractValidationFailed { reason })?;

        let idempotency_key = format!(
            "{}:{}:{}:{}",
            session_correlation_id.trim(),
            recipe.achievement_id,
            idx,
            step.step_id
        );
        let env = OperationEnvelopeV1 {
            schema_version: OPERATION_ENVELOPE_SCHEMA_V1,
            correlation_id: session_correlation_id.trim().to_string(),
            causation_id: prev_idempotency_key.clone(),
            idempotency_key: idempotency_key.clone(),
            deprecation: None,
            payload: req,
        };
        env.validate_envelope()
            .map_err(|reason| AchievementCompileError::ContractValidationFailed { reason })?;
        prev_idempotency_key = Some(idempotency_key);
        envelopes.push(env);
    }

    let goal = UniversalGoal {
        goal_id: format!("goal.{}", recipe.achievement_id),
        workspace_id: workspace_id.to_string(),
        scope: GoalScope::Activity,
        verb_steps: capability_steps,
        exact_identity: exact_identity.cloned(),
        target_predicates: vec![
            format!("advancement:{}", recipe.advancement_key),
            format!(
                "reward:{}>={:.2}",
                recipe.reward.reward_ratio_fact_id, recipe.reward.min_reward_ratio
            ),
        ],
        constraints: GoalConstraints {
            forbidden_actions: AUTHORITATIVE_KEEP_OUT_ACTIONS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            locked_inventory_tags: vec!["world_save".to_string()],
            require_exact_identity: true,
            require_verified_postcondition: true,
        },
        budget: GoalBudget {
            max_duration_ms: recipe.total_budget_ms,
            max_attempts: 1,
            max_energy_cost: 1.0,
            cooldown_ms: recipe.cooldown_ms,
        },
        evidence_gate: EvidenceGate {
            require_replay_verification: true,
            min_postcondition_confidence: 0.90,
            require_receipt_chain: true,
        },
        priority_weight: recipe.priority_weight,
        is_custom_unverified: false,
    };

    if goal.has_mutating_steps() {
        let verified = exact_identity
            .map(|id| id.verified && id.workspace_id == workspace_id)
            .unwrap_or(false);
        if !verified {
            return Err(AchievementCompileError::UnverifiedTargetIdentity);
        }
    }

    goal.validate(bound_capabilities).map_err(|e| {
        AchievementCompileError::ContractValidationFailed {
            reason: format!("{e:?}"),
        }
    })?;

    Ok(CompiledAchievementChain {
        achievement_id: recipe.achievement_id.clone(),
        goal,
        envelopes,
    })
}

/// Misfire handling policy for extended achievement chains (`Slice C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementMisfirePolicy {
    /// Skip an overdue milestone whose window expired and advance to the next eligible milestone.
    SkipOverdue,
    /// Abort the entire session chain when a milestone misses its deadline.
    AbortSession,
}

/// Fault or preemption signals observed on a session tick (`Slice C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionInterruption {
    /// Operator moved mouse/keyboard or revoked lease.
    UserTakeover,
    /// Operator pressed explicit pause or emergency hard-stop (`F12`).
    HardStop,
    /// Target window lost foreground focus.
    FocusLost,
    /// Loading screen or world-generation modal detected.
    LoadingScreen,
    /// Frame timestamp exceeded freshness budget.
    StaleFrame,
    /// Conflicting or ambiguous HUD/reward observation.
    AmbiguousObservation,
    /// Post-step OS key/button cleanup could not be verified.
    UnverifiedCleanup,
}

/// Outcome of advancing one tick on [`ExtendedAchievementSession`] (`Slice C`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SessionStepOutcome {
    /// Executed or advanced one envelope step inside the active achievement.
    DispatchedStep {
        /// Active achievement ID.
        achievement_id: String,
        /// Envelope idempotency key.
        idempotency_key: String,
        /// Step index within the chain.
        step_index: usize,
    },
    /// Active achievement reached verified terminal reward and recorded a durable milestone.
    MilestoneCompleted {
        /// Completed achievement ID.
        achievement_id: String,
        /// Cooldown expiry timestamp (`now_ms + cooldown_ms`).
        cooldown_until_ms: u64,
    },
    /// Skipped an overdue milestone per [`AchievementMisfirePolicy::SkipOverdue`].
    MilestoneSkippedMisfire {
        /// Skipped achievement ID.
        achievement_id: String,
    },
    /// Waiting cleanly for inter-achievement pacing cooldown with zero held keys.
    PacingCooldownHold {
        /// Timestamp when next milestone may start.
        resume_not_before_ms: u64,
    },
    /// Session halted fail-closed with all virtual/OS keys verified released (`keys_released == true`).
    HaltedFailClosed {
        /// Exact halt reason.
        reason: String,
        /// Always `true` on clean release latch; never leaves stuck keys.
        keys_released: bool,
    },
    /// Every milestone in the bounded session completed or was accounted for within total budget.
    SessionCompleted {
        /// Ordered list of verified completed achievement IDs.
        completed_milestones: Vec<String>,
    },
}

/// Extended-run multi-achievement session coordinator (`Slice C`).
///
/// Arbitrates competing achievements deterministically by `(priority_weight DESC, achievement_id ASC)`,
/// enforces single-lease ownership, total runtime cap, pacing cooldowns, misfire policy, and
/// immediate fail-closed key release on takeover/hard-stop/focus-loss/loading/stale-frame.
#[derive(Debug, Clone)]
pub struct ExtendedAchievementSession {
    chains: Vec<CompiledAchievementChain>,
    deadlines_ms: BTreeMap<String, u64>,
    misfire_policy: AchievementMisfirePolicy,
    session_started_ms: u64,
    max_total_runtime_ms: u64,
    inter_milestone_pacing_ms: u64,
    pinned_lease_generation: u64,
    completed: BTreeSet<String>,
    skipped: BTreeSet<String>,
    completed_order: Vec<String>,
    active_chain_idx: Option<usize>,
    active_step_idx: usize,
    next_pacing_ready_ms: u64,
    processed_idempotency_keys: BTreeSet<String>,
    hard_latched_stop: Option<String>,
    held_keys_active: bool,
}

impl ExtendedAchievementSession {
    /// Constructs a new bounded multi-achievement session under a single `pinned_lease_generation`.
    #[must_use]
    pub fn new(
        mut chains: Vec<CompiledAchievementChain>,
        deadlines_ms: BTreeMap<String, u64>,
        misfire_policy: AchievementMisfirePolicy,
        session_started_ms: u64,
        max_total_runtime_ms: u64,
        inter_milestone_pacing_ms: u64,
        pinned_lease_generation: u64,
    ) -> Self {
        chains.sort_by(|a, b| {
            b.goal
                .priority_weight
                .partial_cmp(&a.goal.priority_weight)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.achievement_id.cmp(&b.achievement_id))
        });
        Self {
            chains,
            deadlines_ms,
            misfire_policy,
            session_started_ms,
            max_total_runtime_ms,
            inter_milestone_pacing_ms,
            pinned_lease_generation,
            completed: BTreeSet::new(),
            skipped: BTreeSet::new(),
            completed_order: Vec::new(),
            active_chain_idx: None,
            active_step_idx: 0,
            next_pacing_ready_ms: session_started_ms,
            processed_idempotency_keys: BTreeSet::new(),
            hard_latched_stop: None,
            held_keys_active: false,
        }
    }

    /// Returns `true` iff no virtual/physical movement or interaction keys remain held.
    #[must_use]
    pub const fn keys_cleanly_released(&self) -> bool {
        !self.held_keys_active
    }

    /// Returns the ordered list of durably completed achievement milestones so far.
    #[must_use]
    pub fn completed_milestones(&self) -> &[String] {
        &self.completed_order
    }

    /// Advances the session by one deterministic tick.
    pub fn tick(
        &mut self,
        now_ms: u64,
        caller_lease_generation: u64,
        interruption: Option<SessionInterruption>,
        terminal_reward_verified: bool,
    ) -> SessionStepOutcome {
        if let Some(latched) = &self.hard_latched_stop {
            self.held_keys_active = false;
            return SessionStepOutcome::HaltedFailClosed {
                reason: latched.clone(),
                keys_released: true,
            };
        }

        if caller_lease_generation != self.pinned_lease_generation {
            self.held_keys_active = false;
            let reason = format!(
                "lease_generation_mismatch: expected {}, got {}",
                self.pinned_lease_generation, caller_lease_generation
            );
            self.hard_latched_stop = Some(reason.clone());
            return SessionStepOutcome::HaltedFailClosed {
                reason,
                keys_released: true,
            };
        }

        if let Some(fault) = interruption {
            self.held_keys_active = false;
            let reason = format!("preempted:{fault:?}");
            self.hard_latched_stop = Some(reason.clone());
            return SessionStepOutcome::HaltedFailClosed {
                reason,
                keys_released: true,
            };
        }

        if now_ms.saturating_sub(self.session_started_ms) > self.max_total_runtime_ms {
            self.held_keys_active = false;
            let reason = "total_session_budget_exhausted".to_string();
            self.hard_latched_stop = Some(reason.clone());
            return SessionStepOutcome::HaltedFailClosed {
                reason,
                keys_released: true,
            };
        }

        if self.active_chain_idx.is_none() && now_ms < self.next_pacing_ready_ms {
            self.held_keys_active = false;
            return SessionStepOutcome::PacingCooldownHold {
                resume_not_before_ms: self.next_pacing_ready_ms,
            };
        }

        if self.active_chain_idx.is_none() {
            let next_idx = self.chains.iter().position(|c| {
                !self.completed.contains(&c.achievement_id)
                    && !self.skipped.contains(&c.achievement_id)
            });
            let Some(idx) = next_idx else {
                self.held_keys_active = false;
                return SessionStepOutcome::SessionCompleted {
                    completed_milestones: self.completed_order.clone(),
                };
            };

            let ach_id = self.chains[idx].achievement_id.clone();
            if let Some(&deadline) = self.deadlines_ms.get(&ach_id) {
                if now_ms > deadline {
                    self.held_keys_active = false;
                    match self.misfire_policy {
                        AchievementMisfirePolicy::SkipOverdue => {
                            self.skipped.insert(ach_id.clone());
                            return SessionStepOutcome::MilestoneSkippedMisfire {
                                achievement_id: ach_id,
                            };
                        }
                        AchievementMisfirePolicy::AbortSession => {
                            let reason = format!("milestone_misfire_abort:{ach_id}");
                            self.hard_latched_stop = Some(reason.clone());
                            return SessionStepOutcome::HaltedFailClosed {
                                reason,
                                keys_released: true,
                            };
                        }
                    }
                }
            }
            self.active_chain_idx = Some(idx);
            self.active_step_idx = 0;
        }

        let Some(chain_idx) = self.active_chain_idx else {
            self.held_keys_active = false;
            return SessionStepOutcome::SessionCompleted {
                completed_milestones: self.completed_order.clone(),
            };
        };

        let chain = &self.chains[chain_idx];
        if self.active_step_idx < chain.envelopes.len() {
            let env = &chain.envelopes[self.active_step_idx];
            if !self
                .processed_idempotency_keys
                .insert(env.idempotency_key.clone())
            {
                self.held_keys_active = false;
                let reason = format!("duplicate_idempotency_key:{}", env.idempotency_key);
                self.hard_latched_stop = Some(reason.clone());
                return SessionStepOutcome::HaltedFailClosed {
                    reason,
                    keys_released: true,
                };
            }
            let step_index = self.active_step_idx;
            self.active_step_idx += 1;
            self.held_keys_active = true;

            // Release held keys immediately at step boundary before returning receipt.
            self.held_keys_active = false;
            return SessionStepOutcome::DispatchedStep {
                achievement_id: chain.achievement_id.clone(),
                idempotency_key: env.idempotency_key.clone(),
                step_index,
            };
        }

        self.held_keys_active = false;
        if !terminal_reward_verified {
            let reason = format!("unverified_terminal_reward:{}", chain.achievement_id);
            self.hard_latched_stop = Some(reason.clone());
            return SessionStepOutcome::HaltedFailClosed {
                reason,
                keys_released: true,
            };
        }

        let ach_id = chain.achievement_id.clone();
        let cooldown_ms = chain
            .goal
            .budget
            .cooldown_ms
            .max(self.inter_milestone_pacing_ms);
        self.completed.insert(ach_id.clone());
        self.completed_order.push(ach_id.clone());
        self.active_chain_idx = None;
        self.active_step_idx = 0;
        self.next_pacing_ready_ms = now_ms.saturating_add(cooldown_ms);

        SessionStepOutcome::MilestoneCompleted {
            achievement_id: ach_id,
            cooldown_until_ms: self.next_pacing_ready_ms,
        }
    }
}

/// Holdout reward rejection reason (`Slice D`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldoutRewardVerdict {
    /// Advancement toast, contrast threshold, freshness, and achievement-matched reward delta all passed.
    VerifiedReward,
    /// Rejected because the advancement toast was a duplicate from an earlier firing.
    DuplicateAdvancementToast,
    /// Rejected because `reward_captured_at_ms < decision_started_at_ms` or exceeded max staleness.
    StaleRewardReadout,
    /// Rejected because the reward delta came from a different achievement ID.
    MismatchedAchievementReward,
    /// Rejected because toast contrast, toast text, or scalar reward delta missed threshold.
    BelowRewardOrContrastThreshold,
}

/// Result of offline calibration tuning and held-out scorecard evaluation (`Slice D`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AchievementHoldoutEvaluation {
    /// Number of calibration entries read by the tuner.
    pub calibration_entries_used: usize,
    /// Number of held-out entries evaluated (never exposed to tuner).
    pub held_out_entries_evaluated: usize,
    /// Tuned minimum toast contrast threshold derived strictly from calibration entries.
    pub tuned_min_toast_contrast: f64,
    /// Digest-bound candidate patch set staging the tuned threshold for human review.
    pub candidate_patch: CandidatePatchSet,
    /// Per-entry holdout verdicts keyed by `entry_id`.
    pub holdout_verdicts: BTreeMap<String, HoldoutRewardVerdict>,
    /// Canonical `replay-scorecard-v1` grading result over held-out cases.
    pub scorecard: ReplayScorecardResult,
}

/// Evaluates a single held-out entry against its recipe and tuned contrast threshold (`Slice D`).
pub fn verify_holdout_entry_reward(
    entry: &AchievementCorpusEntry,
    recipe: &AchievementRecipe,
    min_toast_contrast: f64,
    max_reward_window_ms: u64,
) -> HoldoutRewardVerdict {
    if entry.duplicate_toast {
        return HoldoutRewardVerdict::DuplicateAdvancementToast;
    }
    if entry.reward_captured_at_ms < entry.decision_started_at_ms
        || entry
            .reward_captured_at_ms
            .saturating_sub(entry.decision_started_at_ms)
            > max_reward_window_ms
    {
        return HoldoutRewardVerdict::StaleRewardReadout;
    }
    if entry.observed_reward_achievement_id != recipe.achievement_id {
        return HoldoutRewardVerdict::MismatchedAchievementReward;
    }
    let text_matches = entry
        .observed_toast_text
        .to_ascii_lowercase()
        .contains(&recipe.reward.expected_toast_substring.to_ascii_lowercase());
    if !text_matches
        || entry.observed_toast_contrast < min_toast_contrast
        || entry.observed_reward_ratio < recipe.reward.min_reward_ratio
    {
        return HoldoutRewardVerdict::BelowRewardOrContrastThreshold;
    }
    HoldoutRewardVerdict::VerifiedReward
}

fn tune_contrast_from_calibration_only(calibration_entries: &[&AchievementCorpusEntry]) -> f64 {
    let min_observed = calibration_entries
        .iter()
        .map(|e| e.observed_toast_contrast)
        .fold(1.0_f64, f64::min);
    // Conservative 0.03 margin below calibration floor, clamped to [0.40, 0.90].
    (min_observed - 0.03).clamp(0.40, 0.90)
}

/// Runs calibration-only threshold tuning, builds a digest-bound [`CandidatePatchSet`], and grades
/// `CorpusSplit::HeldOut` entries through [`score_replay_report_json`] (`Slice D`).
pub fn tune_and_verify_holdout(
    manifest: &AchievementCorpusManifest,
    base_hud_calib_content: &str,
) -> Result<AchievementHoldoutEvaluation, String> {
    validate_corpus_manifest(manifest).map_err(|e| format!("{e:?}"))?;

    let calibration_only: Vec<&AchievementCorpusEntry> = manifest
        .entries
        .iter()
        .filter(|e| e.split == CorpusSplit::Calibration)
        .collect();
    let held_out_only: Vec<&AchievementCorpusEntry> = manifest
        .entries
        .iter()
        .filter(|e| e.split == CorpusSplit::HeldOut)
        .collect();

    let tuned_min_toast_contrast = tune_contrast_from_calibration_only(&calibration_only);

    let base_digest = sha256_hex(base_hud_calib_content.as_bytes());
    let cal_trace_material: String = calibration_only
        .iter()
        .map(|e| format!("{}:{}", e.entry_id, e.datapack_sha256))
        .collect::<Vec<_>>()
        .join("|");
    let source_trace_digest = sha256_hex(cal_trace_material.as_bytes());

    let replace_block = format!(
        "{}\n// candidate_tuned_advancement_toast_min_contrast: {:.4}",
        base_hud_calib_content.trim_end(),
        tuned_min_toast_contrast
    );
    let candidate_patch = CandidatePatchSet::build(
        PatchProvenance {
            generator_id: "mc_achievement_ops.calibration_tuner.v1".to_string(),
            source_trace_digest: source_trace_digest.clone(),
            target_workspace_slug: manifest.workspace_id.clone(),
        },
        vec![CandidateHunkSpec {
            file_path: "games/minecraft/hud-calib.json".to_string(),
            base_digest: Some(base_digest),
            search_block: base_hud_calib_content.trim_end().to_string(),
            replace_block,
            rationale: format!(
                "Calibrated advancement toast min_contrast={tuned_min_toast_contrast:.4} from {} calibration worlds (0 held-out reads)",
                calibration_only.len()
            ),
        }],
    )
    .map_err(|e| format!("CandidatePatchSet::build: {e:?}"))?;

    let recipes_by_id: BTreeMap<&str, &AchievementRecipe> = manifest
        .recipes
        .iter()
        .map(|r| (r.achievement_id.as_str(), r))
        .collect();

    let mut holdout_verdicts = BTreeMap::new();
    let mut scorecard_cases = Vec::with_capacity(held_out_only.len());

    for entry in &held_out_only {
        let recipe = recipes_by_id
            .get(entry.achievement_id.as_str())
            .copied()
            .ok_or_else(|| format!("missing recipe for '{}'", entry.achievement_id))?;
        let verdict = verify_holdout_entry_reward(
            entry,
            recipe,
            tuned_min_toast_contrast,
            recipe.total_budget_ms,
        );
        let verified = verdict == HoldoutRewardVerdict::VerifiedReward;
        holdout_verdicts.insert(entry.entry_id.clone(), verdict);

        let expected_action = format!("complete:{}", entry.achievement_id);
        let recommended_action = if verified {
            serde_json::Value::String(expected_action.clone())
        } else {
            serde_json::Value::Null
        };
        scorecard_cases.push(serde_json::json!({
            "id": entry.entry_id,
            "encounterId": format!("{}:seed:{}", entry.achievement_id, entry.world_seed),
            "counterfactual": false,
            "expectedAction": expected_action,
            "recommendedAction": recommended_action,
            "actualAction": if verified {
                serde_json::Value::String(format!("complete:{}", entry.achievement_id))
            } else {
                serde_json::Value::Null
            },
            "outcome": if verified { "verified" } else { "unknown" }
        }));
    }

    let report_json = serde_json::json!({
        "schemaVersion": REPLAY_SCORECARD_SCHEMA_VERSION,
        "source": "mc_achievement_ops.holdout",
        "snapshotRevision": manifest.pinned_build_sha256,
        "packRevision": source_trace_digest,
        "cases": scorecard_cases
    })
    .to_string();

    let thresholds = ReplayScorecardThresholds {
        min_labeled_cases: held_out_only.len(),
        min_labeled_coverage: 1.0,
        min_accuracy: 1.0,
    };
    let scorecard = score_replay_report_json(&report_json, thresholds)?;

    Ok(AchievementHoldoutEvaluation {
        calibration_entries_used: calibration_only.len(),
        held_out_entries_evaluated: held_out_only.len(),
        tuned_min_toast_contrast,
        candidate_patch,
        holdout_verdicts,
        scorecard,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::replay_scorecard::ReplayGateStatus;
    use std::path::PathBuf;

    fn sample_identity() -> ExactIdentityRef {
        ExactIdentityRef {
            workspace_id: "minecraft".to_string(),
            entity_id: "world:disposable_ach_01".to_string(),
            display_name: "Disposable Achievement World".to_string(),
            observed_epoch_ms: 1_000,
            verified: true,
        }
    }

    fn sample_bound_caps() -> Vec<String> {
        vec![
            "MoveForward".to_string(),
            "Interact".to_string(),
            "OpenInventory".to_string(),
            "vital.health_ratio".to_string(),
            "vital.hunger_ratio".to_string(),
            "hud.prompt_text".to_string(),
        ]
    }

    fn workspace_corpus_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../workspaces/minecraft-achievements/corpus_manifest.json")
    }

    #[test]
    fn slice_a_and_b_corpus_validates_and_compiler_fails_closed_on_negatives() {
        let manifest =
            load_and_validate_corpus_file(&workspace_corpus_path()).expect("valid corpus");
        assert_eq!(manifest.recipes.len(), 3);
        assert_eq!(manifest.entries.len(), 7);

        let id = sample_identity();
        let caps = sample_bound_caps();
        let chain = compile_achievement_to_envelopes(
            &manifest.recipes[0],
            "minecraft",
            &manifest.pinned_build_sha256,
            Some(&id),
            &caps,
            "corr-mc-ach-01",
        )
        .expect("stone age compiles");
        assert_eq!(chain.envelopes.len(), 3);
        assert_eq!(chain.goal.workspace_id, "minecraft");

        // Negative 1: unpinned "auto" build fingerprint fails closed.
        let err_auto = compile_achievement_to_envelopes(
            &manifest.recipes[0],
            "minecraft",
            "auto",
            Some(&id),
            &caps,
            "corr-mc-ach-01",
        )
        .unwrap_err();
        assert!(matches!(
            err_auto,
            AchievementCompileError::UnpinnedBuildFingerprint { .. }
        ));

        // Negative 2: unknown verb fails closed.
        let mut bad_verb = manifest.recipes[0].clone();
        bad_verb.steps[1].verb = "TeleportHack".to_string();
        let err_verb = compile_achievement_to_envelopes(
            &bad_verb,
            "minecraft",
            &manifest.pinned_build_sha256,
            Some(&id),
            &caps,
            "corr-mc-ach-01",
        )
        .unwrap_err();
        assert!(matches!(
            err_verb,
            AchievementCompileError::UnknownCapabilityVerb { .. }
        ));

        // Negative 3: missing reward fact fails closed.
        let mut no_reward = manifest.recipes[0].clone();
        no_reward.reward.expected_toast_substring.clear();
        let err_reward = compile_achievement_to_envelopes(
            &no_reward,
            "minecraft",
            &manifest.pinned_build_sha256,
            Some(&id),
            &caps,
            "corr-mc-ach-01",
        )
        .unwrap_err();
        assert!(matches!(
            err_reward,
            AchievementCompileError::MissingRewardFact { .. }
        ));

        // Negative 4: over-budget step fails closed.
        let mut over_budget = manifest.recipes[0].clone();
        over_budget.steps[1].budget_ms = over_budget.max_step_budget_ms + 1;
        let err_budget = compile_achievement_to_envelopes(
            &over_budget,
            "minecraft",
            &manifest.pinned_build_sha256,
            Some(&id),
            &caps,
            "corr-mc-ach-01",
        )
        .unwrap_err();
        assert!(matches!(
            err_budget,
            AchievementCompileError::StepBudgetExceeded { .. }
        ));

        // Negative 5: keep_out action ("overwrite_save") fails closed.
        let mut keep_out = manifest.recipes[0].clone();
        keep_out.steps[2].intent = "overwrite_save_slot".to_string();
        let err_keep_out = compile_achievement_to_envelopes(
            &keep_out,
            "minecraft",
            &manifest.pinned_build_sha256,
            Some(&id),
            &caps,
            "corr-mc-ach-01",
        )
        .unwrap_err();
        assert!(matches!(
            err_keep_out,
            AchievementCompileError::ForbiddenKeepOutAction { .. }
        ));
    }

    #[test]
    fn slice_c_extended_session_arbitrates_respects_misfire_pacing_and_releases_keys_on_takeover() {
        let manifest =
            load_and_validate_corpus_file(&workspace_corpus_path()).expect("valid corpus");
        let id = sample_identity();
        let caps = sample_bound_caps();
        let chains: Vec<CompiledAchievementChain> = manifest
            .recipes
            .iter()
            .map(|r| {
                compile_achievement_to_envelopes(
                    r,
                    "minecraft",
                    &manifest.pinned_build_sha256,
                    Some(&id),
                    &caps,
                    "corr-session-01",
                )
                .expect("compile")
            })
            .collect();

        // Mark `mc.husbandry.plant_seed` with an expired deadline so SkipOverdue skips it.
        let mut deadlines = BTreeMap::new();
        deadlines.insert("mc.husbandry.plant_seed".to_string(), 1_500);

        let mut session = ExtendedAchievementSession::new(
            chains.clone(),
            deadlines,
            AchievementMisfirePolicy::SkipOverdue,
            1_000,
            60_000,
            2_000,
            77,
        );

        // Highest priority is `mc.redstone.trigger_dispenser` (weight 1.5, 3 steps).
        for step_idx in 0..3 {
            let out = session.tick(1_100 + step_idx * 100, 77, None, false);
            assert!(matches!(
                out,
                SessionStepOutcome::DispatchedStep { ref achievement_id, .. }
                if achievement_id == "mc.redstone.trigger_dispenser"
            ));
            assert!(session.keys_cleanly_released());
        }
        let done_first = session.tick(1_500, 77, None, true);
        assert!(matches!(
            done_first,
            SessionStepOutcome::MilestoneCompleted { ref achievement_id, cooldown_until_ms: 4_500 }
            if achievement_id == "mc.redstone.trigger_dispenser"
        ));

        // During cooldown window (t = 2_000 < 4_500), session holds cleanly.
        assert!(matches!(
            session.tick(2_000, 77, None, false),
            SessionStepOutcome::PacingCooldownHold {
                resume_not_before_ms: 4_500
            }
        ));

        // Next priority is `mc.story.mine_stone` (weight 1.2, 3 steps).
        for step_idx in 0..3 {
            let _ = session.tick(4_600 + step_idx * 100, 77, None, false);
        }
        let _ = session.tick(5_000, 77, None, true);

        // After cooldown (t = 10_500 > deadline 1_500), `mc.husbandry.plant_seed` misfires & skips.
        assert!(matches!(
            session.tick(10_500, 77, None, false),
            SessionStepOutcome::MilestoneSkippedMisfire { ref achievement_id }
            if achievement_id == "mc.husbandry.plant_seed"
        ));
        assert!(matches!(
            session.tick(10_600, 77, None, false),
            SessionStepOutcome::SessionCompleted { .. }
        ));
        assert_eq!(
            session.completed_milestones(),
            &[
                "mc.redstone.trigger_dispenser".to_string(),
                "mc.story.mine_stone".to_string()
            ]
        );

        // User takeover / hard-stop immediately latches fail-closed with zero stuck keys.
        let mut interrupted = ExtendedAchievementSession::new(
            chains,
            BTreeMap::new(),
            AchievementMisfirePolicy::AbortSession,
            1_000,
            60_000,
            1_000,
            77,
        );
        let _ = interrupted.tick(1_100, 77, None, false);
        let halted = interrupted.tick(1_200, 77, Some(SessionInterruption::UserTakeover), false);
        assert_eq!(
            halted,
            SessionStepOutcome::HaltedFailClosed {
                reason: "preempted:UserTakeover".to_string(),
                keys_released: true,
            }
        );
        assert!(interrupted.keys_cleanly_released());
        // Latch never auto-clears on subsequent ticks.
        assert!(matches!(
            interrupted.tick(5_000, 77, None, true),
            SessionStepOutcome::HaltedFailClosed {
                keys_released: true,
                ..
            }
        ));
    }

    #[test]
    fn slice_d_holdout_tuning_passes_clean_holdouts_and_rejects_duplicate_stale_and_wrong_rewards()
    {
        let manifest =
            load_and_validate_corpus_file(&workspace_corpus_path()).expect("valid corpus");
        let eval = tune_and_verify_holdout(&manifest, r#"{"schema_version": 1}"#)
            .expect("holdout evaluation");
        assert_eq!(eval.calibration_entries_used, 4);
        assert_eq!(eval.held_out_entries_evaluated, 3);
        assert_eq!(eval.scorecard.status, ReplayGateStatus::Pass);
        assert_eq!(eval.candidate_patch.hunks.len(), 1);

        let recipe = &manifest.recipes[0];
        let clean_entry = manifest
            .entries
            .iter()
            .find(|e| e.entry_id == "holdout-seed-201-stone")
            .expect("holdout stone");

        // Negative 1: duplicate toast rejected.
        let mut dup = clean_entry.clone();
        dup.duplicate_toast = true;
        assert_eq!(
            verify_holdout_entry_reward(&dup, recipe, eval.tuned_min_toast_contrast, 15_000),
            HoldoutRewardVerdict::DuplicateAdvancementToast
        );

        // Negative 2: stale reward timestamp (< decision_started_at_ms) rejected.
        let mut stale = clean_entry.clone();
        stale.reward_captured_at_ms = stale.decision_started_at_ms - 1;
        assert_eq!(
            verify_holdout_entry_reward(&stale, recipe, eval.tuned_min_toast_contrast, 15_000),
            HoldoutRewardVerdict::StaleRewardReadout
        );

        // Negative 3: reward from a different achievement rejected.
        let mut wrong_ach = clean_entry.clone();
        wrong_ach.observed_reward_achievement_id = "mc.husbandry.plant_seed".to_string();
        assert_eq!(
            verify_holdout_entry_reward(&wrong_ach, recipe, eval.tuned_min_toast_contrast, 15_000),
            HoldoutRewardVerdict::MismatchedAchievementReward
        );
    }
}
