#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `operation_envelope`: Versioned `OperationEnvelopeV1`, `TypedFunctionRequest`, and
//! knowledge-backed admissibility router (`PROP-FNREQ-01`, absorbing `PROP-AFFORDANCE-01`
//! and the `Merlin`/`Guild` Operation Envelope v1 contract).
//!
//! Guarantees:
//! 1. Cards request semantic intents (`MoveForward`, `EquipEffectiveTool`, `OpenSpellbook`) —
//!    never raw VK/scan codes.
//! 2. Repeated `idempotency_key` values deduplicate atomically via [`AtomicTaskDeduplicator`].
//! 3. Preconditions check live ratios, OCR substrings, [`TickRubricFrame`] modal flags, and
//!    [`KnowledgeRevisionIndex`] entity relationships (`effective_against`, `requires`, `uses`).
//! 4. Resolution receipts set `outcome_verified = false` until a post-action observation
//!    independently confirms `postcondition`.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.operation.admissibility",
        inputs: &["operation-envelope", "facts"],
        outputs: &["admission-verdict"],
        subscribes: &[
            crate::data_service::DataTopic::Context,
            crate::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::adapter_manifest::{archetype_default_keymap, AdapterManifest};
use crate::knowledge_index::KnowledgeRevisionIndex;
use crate::mimicry::BindingStatus;
use crate::negative_contracts::{AtomicTaskDeduplicator, IngestVerdict};

/// Canonical schema version for `OperationEnvelopeV1`.
pub const OPERATION_ENVELOPE_SCHEMA_V1: u32 = 1;

/// Explicit contract compatibility / retirement metadata (`Merlin` / `Guild` fold).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractDeprecationNotice {
    /// Version or date when deprecation began (`"0.9.0"` or `"2026-12-01"`).
    pub deprecated_since: String,
    /// Version or date after which the legacy alias will be removed.
    pub sunset_after: String,
    /// Canonical replacement command or intent name.
    pub replacement: String,
}

/// Canonical M2M / card-to-router envelope carrying correlation, causation, and idempotency metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationEnvelopeV1<T> {
    /// Must equal [`OPERATION_ENVELOPE_SCHEMA_V1`] (`1`).
    pub schema_version: u32,
    /// Non-empty trace correlation ID shared across causal hops.
    pub correlation_id: String,
    /// Optional upstream event/receipt ID that triggered this operation.
    #[serde(default)]
    pub causation_id: Option<String>,
    /// Non-empty caller-assigned idempotency token preventing duplicate dispatch.
    pub idempotency_key: String,
    /// Optional deprecation metadata when invoking a transitional command alias.
    #[serde(default)]
    pub deprecation: Option<ContractDeprecationNotice>,
    /// Typed inner request payload.
    pub payload: T,
}

impl<T> OperationEnvelopeV1<T> {
    /// Validates `schema_version == 1` and non-empty `correlation_id` / `idempotency_key`.
    pub fn validate_envelope(&self) -> Result<(), String> {
        if self.schema_version != OPERATION_ENVELOPE_SCHEMA_V1 {
            return Err(format!(
                "unsupported OperationEnvelope schema_version {} (expected {})",
                self.schema_version, OPERATION_ENVELOPE_SCHEMA_V1
            ));
        }
        if self.correlation_id.trim().is_empty() {
            return Err("correlation_id must be non-empty".to_string());
        }
        if self.idempotency_key.trim().is_empty() {
            return Err("idempotency_key must be non-empty".to_string());
        }
        Ok(())
    }
}

/// Declarative precondition or postcondition predicate over typed facts, modal flags, and knowledge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FactPrecondition {
    /// Requires `ratios[fact_id] >= min`.
    RatioAtLeast {
        /// Fact key (`vital.health_ratio`).
        fact_id: String,
        /// Inclusive lower bound.
        min: f64,
    },
    /// Requires `ratios[fact_id] < max`.
    RatioBelow {
        /// Fact key.
        fact_id: String,
        /// Exclusive upper bound.
        max: f64,
    },
    /// Requires `texts[fact_id]` to contain `needle` (ASCII case-insensitive).
    TextContains {
        /// Fact key (`hud.prompt_text`).
        fact_id: String,
        /// Required substring.
        needle: String,
    },
    /// Requires `(modal_flags & bit_mask) == bit_mask`.
    ModalFlagSet {
        /// Modal bitmask from `TickRubricFrame` / `NormalizedScreenState`.
        bit_mask: u32,
    },
    /// Requires `(modal_flags & bit_mask) == 0`.
    ModalFlagClear {
        /// Modal bitmask that must be clear (`0`).
        bit_mask: u32,
    },
    /// Requires `KnowledgeRevisionIndex` to contain an outgoing edge `(subject, relation_type, expected_object_id)`.
    KnowledgeRelationRequired {
        /// Observed entity display name (`"Creeper"`).
        subject_entity_name: String,
        /// Predicate (`"effective_against"`, `"requires"`, `"uses"`).
        relation_type: String,
        /// Expected object entity ID (`"tool.diamond_sword"`).
        expected_object_id: String,
    },
}

/// Read-only observation context borrowed when evaluating [`FactPrecondition`]s.
#[derive(Debug, Clone, Default)]
pub struct FactEvaluationContext {
    /// Known scalar meter/gauge ratios (`[0.0, 1.0]`).
    pub ratios: BTreeMap<String, f64>,
    /// Known OCR / UIA text facts.
    pub texts: BTreeMap<String, String>,
    /// Active modal bitmask (`TickRubricFrame::modal_flags`).
    pub modal_flags: u32,
}

impl FactPrecondition {
    /// Evaluates this predicate fail-closed against `ctx` and optional `knowledge`.
    pub fn evaluate(
        &self,
        ctx: &FactEvaluationContext,
        knowledge: Option<&KnowledgeRevisionIndex>,
    ) -> Result<(), String> {
        match self {
            Self::RatioAtLeast { fact_id, min } => {
                let actual = ctx
                    .ratios
                    .get(fact_id)
                    .copied()
                    .ok_or_else(|| format!("missing ratio fact '{fact_id}'"))?;
                if !actual.is_finite() || actual < *min {
                    return Err(format!("ratio '{fact_id}'={actual:.3} < min {min:.3}"));
                }
                Ok(())
            }
            Self::RatioBelow { fact_id, max } => {
                let actual = ctx
                    .ratios
                    .get(fact_id)
                    .copied()
                    .ok_or_else(|| format!("missing ratio fact '{fact_id}'"))?;
                if !actual.is_finite() || actual >= *max {
                    return Err(format!("ratio '{fact_id}'={actual:.3} >= max {max:.3}"));
                }
                Ok(())
            }
            Self::TextContains { fact_id, needle } => {
                let txt = ctx
                    .texts
                    .get(fact_id)
                    .ok_or_else(|| format!("missing text fact '{fact_id}'"))?;
                if !txt
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
                {
                    return Err(format!("text '{fact_id}' ('{txt}') missing '{needle}'"));
                }
                Ok(())
            }
            Self::ModalFlagSet { bit_mask } => {
                if (ctx.modal_flags & *bit_mask) != *bit_mask {
                    return Err(format!(
                        "modal_flags 0x{:X} missing required mask 0x{:X}",
                        ctx.modal_flags, bit_mask
                    ));
                }
                Ok(())
            }
            Self::ModalFlagClear { bit_mask } => {
                if (ctx.modal_flags & *bit_mask) != 0 {
                    return Err(format!(
                        "modal_flags 0x{:X} has forbidden mask 0x{:X}",
                        ctx.modal_flags, bit_mask
                    ));
                }
                Ok(())
            }
            Self::KnowledgeRelationRequired {
                subject_entity_name,
                relation_type,
                expected_object_id,
            } => {
                let idx = knowledge.ok_or_else(|| "knowledge index unavailable".to_string())?;
                let ent = idx
                    .borrow_by_name(subject_entity_name.trim())
                    .ok_or_else(|| format!("unknown entity '{subject_entity_name}'"))?;
                let matched = idx.borrow_outgoing(&ent.entity_id).iter().any(|rel| {
                    rel.relation_type == *relation_type
                        && rel.object_entity_id == *expected_object_id
                });
                if !matched {
                    return Err(format!(
                        "entity '{}' lacks relation ({relation_type} -> {expected_object_id})",
                        ent.entity_id
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Card-to-capability semantic function request (`PROP-FNREQ-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedFunctionRequest {
    /// Semantic intent name (`"MoveForward"`, `"Interact"` — raw numeric keycodes are rejected).
    pub intent: String,
    /// Optional string parameters (`target_slot`, `duration_ms`).
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    /// Preconditions that must all hold before provider resolution succeeds.
    #[serde(default)]
    pub preconditions: Vec<FactPrecondition>,
    /// Postcondition checked on post-actuation observation before marking outcome verified.
    pub postcondition: FactPrecondition,
    /// Execution time budget in milliseconds (`> 0`).
    pub budget_ms: u64,
}

impl TypedFunctionRequest {
    /// Ensures `intent` is a semantic identifier (not blank or raw numeric VK code) and `budget_ms > 0`.
    pub fn validate(&self) -> Result<(), String> {
        let trimmed = self.intent.trim();
        if trimmed.is_empty() || trimmed != self.intent {
            return Err("intent must be a non-empty trimmed semantic name".to_string());
        }
        if trimmed.bytes().all(|b| b.is_ascii_digit())
            || trimmed.to_ascii_uppercase().starts_with("VK_")
            || trimmed.to_ascii_uppercase().starts_with("SCANCODE_")
        {
            return Err(format!(
                "cards must not request raw key/scan codes ('{trimmed}'); use a semantic intent"
            ));
        }
        if self.budget_ms == 0 {
            return Err("budget_ms must be > 0".to_string());
        }
        Ok(())
    }
}

/// Deterministic resolution verdict emitted by [`FunctionRequestRouter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FunctionResolutionOutcome {
    /// Resolved to exactly one verified or candidate binding provider.
    Resolved {
        /// Concrete provider identifier.
        provider: String,
        /// Whether the underlying manifest binding is already `Verified`.
        binding_verified: bool,
    },
    /// Deduplicated because `idempotency_key` was already processed.
    IdempotentDuplicate,
    /// Rejected because precondition `failed_index` failed.
    RejectedPrecondition {
        /// Zero-based precondition index.
        failed_index: usize,
        /// Exact failure reason.
        reason: String,
    },
    /// Rejected because no manifest binding or archetype default exists for `intent`.
    RejectedUnknownIntent,
    /// Rejected due to envelope or request schema violation.
    RejectedInvalidRequest {
        /// Error detail.
        reason: String,
    },
}

/// Receipt returned by [`FunctionRequestRouter::resolve`] (`outcome_verified` stays `false` until
/// [`FunctionRequestRouter::verify_postcondition`] confirms the post-action observation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionResolutionReceipt {
    /// Propagated `correlation_id`.
    pub correlation_id: String,
    /// Propagated `idempotency_key`.
    pub idempotency_key: String,
    /// Requested semantic intent.
    pub intent: String,
    /// Resolution verdict.
    pub outcome: FunctionResolutionOutcome,
    /// Surfaced deprecation notice if present on the envelope.
    pub deprecation_warning: Option<String>,
    /// Strictly `false` at resolution/dispatch time; becomes `true` only after postcondition observation passes.
    pub outcome_verified: bool,
}

/// Stateful router enforcing idempotency, precondition admissibility, and single-provider resolution.
#[derive(Debug, Clone)]
pub struct FunctionRequestRouter {
    dedup: AtomicTaskDeduplicator,
}

impl Default for FunctionRequestRouter {
    fn default() -> Self {
        Self::new(256)
    }
}

impl FunctionRequestRouter {
    /// Creates a router with bounded `idempotency_capacity` history.
    #[must_use]
    pub fn new(idempotency_capacity: usize) -> Self {
        Self {
            dedup: AtomicTaskDeduplicator::new(idempotency_capacity),
        }
    }

    /// Evaluates an [`OperationEnvelopeV1<TypedFunctionRequest>`] against `manifest`, `ctx`, and `knowledge`.
    pub fn resolve(
        &mut self,
        envelope: &OperationEnvelopeV1<TypedFunctionRequest>,
        manifest: &AdapterManifest,
        ctx: &FactEvaluationContext,
        knowledge: Option<&KnowledgeRevisionIndex>,
    ) -> FunctionResolutionReceipt {
        let deprecation_warning = envelope.deprecation.as_ref().map(|d| {
            format!(
                "deprecated since {} (sunset {}): use '{}'",
                d.deprecated_since, d.sunset_after, d.replacement
            )
        });

        if let Err(reason) = envelope
            .validate_envelope()
            .and_then(|()| envelope.payload.validate())
        {
            return FunctionResolutionReceipt {
                correlation_id: envelope.correlation_id.clone(),
                idempotency_key: envelope.idempotency_key.clone(),
                intent: envelope.payload.intent.clone(),
                outcome: FunctionResolutionOutcome::RejectedInvalidRequest { reason },
                deprecation_warning,
                outcome_verified: false,
            };
        }

        if self.dedup.ingest(&envelope.idempotency_key) == IngestVerdict::Deduplicated {
            return FunctionResolutionReceipt {
                correlation_id: envelope.correlation_id.clone(),
                idempotency_key: envelope.idempotency_key.clone(),
                intent: envelope.payload.intent.clone(),
                outcome: FunctionResolutionOutcome::IdempotentDuplicate,
                deprecation_warning,
                outcome_verified: false,
            };
        }

        for (idx, pre) in envelope.payload.preconditions.iter().enumerate() {
            if let Err(reason) = pre.evaluate(ctx, knowledge) {
                return FunctionResolutionReceipt {
                    correlation_id: envelope.correlation_id.clone(),
                    idempotency_key: envelope.idempotency_key.clone(),
                    intent: envelope.payload.intent.clone(),
                    outcome: FunctionResolutionOutcome::RejectedPrecondition {
                        failed_index: idx,
                        reason,
                    },
                    deprecation_warning,
                    outcome_verified: false,
                };
            }
        }

        let intent = envelope.payload.intent.as_str();
        let resolved = if let Some(fb) = manifest.requires_functions.get(intent) {
            Some((
                format!("manifest.requires_functions.{intent}"),
                fb.status == BindingStatus::Verified,
            ))
        } else if let Some(slot) = manifest.skeleton_slots.get(intent) {
            Some((
                format!("manifest.skeleton_slots.{intent}"),
                slot.status == BindingStatus::Verified,
            ))
        } else {
            let arch = manifest.archetype.as_deref().unwrap_or("");
            archetype_default_keymap(arch)
                .into_iter()
                .find(|(name, _)| *name == intent)
                .map(|_| (format!("archetype_default.{arch}.{intent}"), false))
        };

        let outcome = match resolved {
            Some((provider, binding_verified)) => FunctionResolutionOutcome::Resolved {
                provider,
                binding_verified,
            },
            None => FunctionResolutionOutcome::RejectedUnknownIntent,
        };

        FunctionResolutionReceipt {
            correlation_id: envelope.correlation_id.clone(),
            idempotency_key: envelope.idempotency_key.clone(),
            intent: envelope.payload.intent.clone(),
            outcome,
            deprecation_warning,
            outcome_verified: false,
        }
    }

    /// Returns the subset of candidate requests whose preconditions currently hold (`PROP-AFFORDANCE-01`).
    #[must_use]
    pub fn admissible_intents(
        requests: &[TypedFunctionRequest],
        manifest: &AdapterManifest,
        ctx: &FactEvaluationContext,
        knowledge: Option<&KnowledgeRevisionIndex>,
    ) -> Vec<String> {
        let arch = manifest.archetype.as_deref().unwrap_or("");
        let defaults = archetype_default_keymap(arch);
        requests
            .iter()
            .filter(|req| {
                req.validate().is_ok()
                    && (manifest.requires_functions.contains_key(&req.intent)
                        || manifest.skeleton_slots.contains_key(&req.intent)
                        || defaults.iter().any(|(n, _)| *n == req.intent))
                    && req
                        .preconditions
                        .iter()
                        .all(|p| p.evaluate(ctx, knowledge).is_ok())
            })
            .map(|r| r.intent.clone())
            .collect()
    }

    /// Verifies `request.postcondition` against a post-action observation context and upgrades
    /// `receipt.outcome_verified` ONLY when the postcondition actually holds.
    pub fn verify_postcondition(
        receipt: &mut FunctionResolutionReceipt,
        request: &TypedFunctionRequest,
        post_ctx: &FactEvaluationContext,
        knowledge: Option<&KnowledgeRevisionIndex>,
    ) -> Result<(), String> {
        if !matches!(receipt.outcome, FunctionResolutionOutcome::Resolved { .. }) {
            return Err("cannot verify postcondition on an unresolved receipt".to_string());
        }
        request.postcondition.evaluate(post_ctx, knowledge)?;
        receipt.outcome_verified = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge_index::{KnowledgeEntityRecord, KnowledgeRelationshipRecord};

    #[test]
    fn resolves_single_provider_enforces_preconditions_idempotency_and_unverified_receipt() {
        let manifest = AdapterManifest::from_json(
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "archetype": "3d-action",
                "requires_functions": {
                    "Attack": { "trigger": { "MouseButton": 1 }, "revision": 1, "status": "Verified", "provenance": "ManualSeed" }
                }
            }"#,
        )
        .unwrap();

        let k_idx = KnowledgeRevisionIndex::build(
            "minecraft",
            "0.2.0",
            alloc::vec![KnowledgeEntityRecord {
                entity_id: "mc.creeper".into(),
                domain_id: "mobs".into(),
                kind: "enemy".into(),
                display_name: "Creeper".into(),
                attributes: BTreeMap::new(),
            }],
            alloc::vec![KnowledgeRelationshipRecord {
                relationship_id: "r1".into(),
                subject_entity_id: "mc.creeper".into(),
                relation_type: "effective_against".into(),
                object_entity_id: "tool.diamond_sword".into(),
            }],
        );

        let mut ctx = FactEvaluationContext::default();
        ctx.ratios.insert("vital.health_ratio".into(), 0.80);

        let req = TypedFunctionRequest {
            intent: "Attack".into(),
            params: BTreeMap::new(),
            preconditions: alloc::vec![
                FactPrecondition::RatioAtLeast {
                    fact_id: "vital.health_ratio".into(),
                    min: 0.50,
                },
                FactPrecondition::KnowledgeRelationRequired {
                    subject_entity_name: "Creeper".into(),
                    relation_type: "effective_against".into(),
                    expected_object_id: "tool.diamond_sword".into(),
                },
            ],
            postcondition: FactPrecondition::ModalFlagClear { bit_mask: 1 },
            budget_ms: 250,
        };

        let env = OperationEnvelopeV1 {
            schema_version: 1,
            correlation_id: "corr-01".into(),
            causation_id: None,
            idempotency_key: "idem-01".into(),
            deprecation: None,
            payload: req.clone(),
        };

        let mut router = FunctionRequestRouter::new(16);
        let mut r1 = router.resolve(&env, &manifest, &ctx, Some(&k_idx));
        assert!(matches!(
            r1.outcome,
            FunctionResolutionOutcome::Resolved {
                binding_verified: true,
                ..
            }
        ));
        // Receipt never claims verified outcome before postcondition check!
        assert!(!r1.outcome_verified);

        // Duplicate idempotency_key is suppressed.
        let r_dup = router.resolve(&env, &manifest, &ctx, Some(&k_idx));
        assert_eq!(
            r_dup.outcome,
            FunctionResolutionOutcome::IdempotentDuplicate
        );

        // Postcondition check upgrades outcome_verified only when satisfied.
        FunctionRequestRouter::verify_postcondition(&mut r1, &req, &ctx, Some(&k_idx)).unwrap();
        assert!(r1.outcome_verified);

        // Raw key code intent is rejected fail-closed.
        let mut bad_req = req.clone();
        bad_req.intent = "87".into();
        let bad_env = OperationEnvelopeV1 {
            schema_version: 1,
            correlation_id: "corr-02".into(),
            causation_id: None,
            idempotency_key: "idem-02".into(),
            deprecation: None,
            payload: bad_req,
        };
        assert!(matches!(
            router
                .resolve(&bad_env, &manifest, &ctx, Some(&k_idx))
                .outcome,
            FunctionResolutionOutcome::RejectedInvalidRequest { .. }
        ));
    }
}
