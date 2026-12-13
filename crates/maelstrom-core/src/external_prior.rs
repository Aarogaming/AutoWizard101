#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `external_prior`: Epistemic `ExternalPrior` store, 6-rung [`TrustLevel`] precedence,
//! binary-hash `StaleVerified` demotion, and `source_id` cascade quarantine
//! (`PROP-EXTERNAL-PRIOR-TRUST-01`).
//!
//! # Purpose & Epistemic Invariants
//! - Community wikis, forum threads, video transcripts, and unverified catalogs are ingested
//!   strictly as schema-locked [`ExternalPrior`]s referencing frozen [`NativeLabel`]s.
//! - **Strict Precedence Rule:**
//!   `Quarantined(0) < ExternalPrior(1) < StaleVerified(2) < ObservedSurface(3) < VerifiedMemory(4) < CrossPlaneConfirmed(5)`.
//!   A prior can seed an `Unobserved` / missing ECS slot on spawn, but can **never** overwrite a
//!   live `ObservedSurface`, `VerifiedMemory`, or `CrossPlaneConfirmed` value.
//! - **Patch Drift & Reputation Decay:** When the target executable's SHA-256 changes, verified
//!   priors bound to an older build drop to [`TrustLevel::StaleVerified`]. When a `source_id`
//!   accumulates `SOURCE_QUARANTINE_THRESHOLD` (`3`) contradictions, all remaining unverified
//!   priors from that `source_id` cascade to [`TrustLevel::Quarantined`].

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry};
use crate::logical_contract::{AttachmentPlane, LogicalValue};
use crate::native_lexicon::{NativeLabel, NativeNamespace};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.epistemic.external-priors",
        inputs: &["external-priors", "live-evidence"],
        outputs: &["trusted-priors", "quarantine-report"],
        subscribes: &[DataTopic::Knowledge, DataTopic::Context],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &["core.lexicon.shadow-ecs"],
};

/// Contradiction count on a single `source_id` that triggers cascade quarantine of all remaining
/// unverified priors from that source.
pub const SOURCE_QUARANTINE_THRESHOLD: u32 = 3;

/// Maximum timeout (`60_000 ms`) allowed for a [`PriorKind::ProceduralStrategy`].
pub const MAX_PRIOR_STRATEGY_TIMEOUT_MS: u32 = 60_000;

/// 6-rung epistemic trust hierarchy (`Quarantined(0) < ... < CrossPlaneConfirmed(5)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TrustLevel {
    /// Contradicted by live evidence or cascade-quarantined from an unreliable source; never used.
    Quarantined = 0,
    /// Preloaded from wiki, forum, video, or unsourced catalog; unverified hypothesis.
    ExternalPrior = 1,
    /// Previously verified, but target executable SHA-256 changed; hint only until re-verified.
    StaleVerified = 2,
    /// Confirmed live by Maelstrom `Surface` sensors (UI/OCR/vision).
    ObservedSurface = 3,
    /// Confirmed live by Marionette `Process` read-only memory/save reads.
    VerifiedMemory = 4,
    /// Independently confirmed by both `Surface` and `Process` planes within tolerance.
    CrossPlaneConfirmed = 5,
}

/// Origin category for an [`ExternalPrior`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorSourceKind {
    /// Community wiki or structured game catalog.
    WikiCatalog,
    /// Forum thread or guide text.
    ForumGuide,
    /// Keyframe + transcript extraction from a gameplay video.
    VideoTranscript,
    /// Automated engine-family default or config file import.
    EngineProfiler,
}

/// Traceable provenance and live falsification counters for one [`ExternalPrior`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorProvenance {
    /// Deterministic hash identifying the source URL, video, or thread.
    pub source_id: u64,
    /// Human-readable source identifier or URL.
    pub source_uri: String,
    /// Origin category.
    pub source_kind: PriorSourceKind,
    /// 64-hex SHA-256 of the target client build this prior was authored/verified against.
    pub app_version_sha256: String,
    /// Number of times live observation confirmed this prior.
    pub confirmations: u32,
    /// Number of times live observation contradicted this prior.
    pub contradictions: u32,
    /// Monotonic ingestion timestamp in milliseconds.
    pub ingested_at_ms: u64,
}

impl PriorProvenance {
    /// Validates non-empty URI and 64-hex `app_version_sha256`.
    pub fn validate(&self) -> Result<(), String> {
        if self.source_uri.trim().is_empty() {
            return Err("prior provenance source_uri cannot be empty".into());
        }
        if self.app_version_sha256.len() != 64
            || !self
                .app_version_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
        {
            return Err(
                "prior provenance app_version_sha256 must be 64 hexadecimal characters".into(),
            );
        }
        Ok(())
    }
}

/// Schema-locked payload carried by an [`ExternalPrior`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PriorKind {
    /// Static entity/archetype fact (e.g. `"w101:high_loremagus"` -> `knowledge.prop.element_or_school = "Balance"`).
    StaticFact {
        /// Target archetype ID (`"w101:enemy-variant-924"`, `"minecraft:creeper"`).
        target_archetype: String,
        /// Optional `reality.*` or `knowledge.*` marker component to seed when unobserved.
        #[serde(default)]
        component: Option<NativeLabel>,
        /// Optional typed property key (`knowledge.*` or `reality.*`).
        #[serde(default)]
        property_key: Option<NativeLabel>,
        /// Optional typed property value.
        #[serde(default)]
        property_value: Option<LogicalValue>,
    },
    /// Bounded procedural fallback rule eligible only when no verified rule matches.
    ProceduralStrategy {
        /// Macro phase name (`"active_combat_turn_based"`, `"active_exploration"`).
        when_phase: String,
        /// Condition tag in `reality.*`, `obs.*`, or `backend.*`.
        condition_tag: NativeLabel,
        /// Preferred abstract affordance tag (`"execute_ability"`, `"interact_target"`).
        prefer_action: String,
        /// Observable postcondition predicate required to promote/confirm.
        expected_postcondition: String,
        /// Bounded execution timeout (`1..=MAX_PRIOR_STRATEGY_TIMEOUT_MS`).
        timeout_ms: u32,
    },
}

impl PriorKind {
    /// Validates schema-locked native labels and value bounds.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::StaticFact {
                target_archetype,
                component,
                property_key,
                property_value,
            } => {
                if target_archetype.trim().is_empty() {
                    return Err("static_fact target_archetype cannot be empty".into());
                }
                if component.is_none() && property_key.is_none() {
                    return Err(
                        "static_fact must specify at least a component or property_key".into(),
                    );
                }
                if let Some(comp) = component {
                    if !matches!(
                        comp.namespace(),
                        NativeNamespace::Reality | NativeNamespace::Knowledge | NativeNamespace::Ui
                    ) {
                        return Err(format!(
                            "static_fact component '{comp}' must be in reality.*, knowledge.*, or ui.*"
                        ));
                    }
                }
                if let Some(key) = property_key {
                    if !matches!(
                        key.namespace(),
                        NativeNamespace::Knowledge | NativeNamespace::Reality
                    ) {
                        return Err(format!(
                            "static_fact property_key '{key}' must be in knowledge.* or reality.*"
                        ));
                    }
                    let Some(val) = property_value else {
                        return Err(
                            "static_fact with property_key must carry property_value".into()
                        );
                    };
                    val.validate()?;
                }
                Ok(())
            }
            Self::ProceduralStrategy {
                when_phase,
                condition_tag,
                prefer_action,
                expected_postcondition,
                timeout_ms,
            } => {
                if when_phase.trim().is_empty()
                    || prefer_action.trim().is_empty()
                    || expected_postcondition.trim().is_empty()
                {
                    return Err(
                        "procedural_strategy phase, prefer_action, and expected_postcondition must be non-empty"
                            .into(),
                    );
                }
                if *timeout_ms == 0 || *timeout_ms > MAX_PRIOR_STRATEGY_TIMEOUT_MS {
                    return Err(format!(
                        "procedural_strategy timeout_ms {timeout_ms} out of bounds (1..={MAX_PRIOR_STRATEGY_TIMEOUT_MS})"
                    ));
                }
                if !matches!(
                    condition_tag.namespace(),
                    NativeNamespace::Reality
                        | NativeNamespace::Obs
                        | NativeNamespace::Backend
                        | NativeNamespace::Ui
                ) {
                    return Err(format!(
                        "procedural_strategy condition_tag '{condition_tag}' has invalid namespace"
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Single epistemic hypothesis or verified fact tracked in [`ExternalPriorStore`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalPrior {
    /// Unique prior identifier.
    pub id: u64,
    /// Current epistemic trust tier.
    pub trust: TrustLevel,
    /// Provenance & falsification counters.
    pub provenance: PriorProvenance,
    /// Schema-locked payload.
    pub kind: PriorKind,
}

impl ExternalPrior {
    /// Validates provenance and payload.
    pub fn validate(&self) -> Result<(), String> {
        if self.id == 0 {
            return Err("external prior id must be >= 1".into());
        }
        self.provenance.validate()?;
        self.kind.validate()
    }
}

/// Summary report of [`ExternalPriorStore`] epistemic distribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorStoreAuditSummary {
    /// Total registered priors.
    pub total_priors: usize,
    /// Priors currently quarantined (`TrustLevel::Quarantined`).
    pub quarantined_count: usize,
    /// Priors at `ExternalPrior` or `StaleVerified`.
    pub unverified_or_stale_count: usize,
    /// Priors at `ObservedSurface` or higher.
    pub verified_count: usize,
    /// Distinct `source_id`s that hit [`SOURCE_QUARANTINE_THRESHOLD`].
    pub quarantined_sources: Vec<u64>,
}

/// In-memory store enforcing non-clobber precedence, build-drift demotion, and source reputation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExternalPriorStore {
    priors: BTreeMap<u64, ExternalPrior>,
    source_contradictions: BTreeMap<u64, u32>,
}

impl ExternalPriorStore {
    /// Creates an empty [`ExternalPriorStore`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a validated [`ExternalPrior`], quarantining it immediately if its `source_id`
    /// already tripped [`SOURCE_QUARANTINE_THRESHOLD`].
    pub fn insert(&mut self, mut prior: ExternalPrior) -> Result<(), String> {
        prior.validate()?;
        if self.priors.contains_key(&prior.id) {
            return Err(format!("duplicate external prior id {}", prior.id));
        }
        if self
            .source_contradictions
            .get(&prior.provenance.source_id)
            .copied()
            .unwrap_or(0)
            >= SOURCE_QUARANTINE_THRESHOLD
            && prior.trust <= TrustLevel::StaleVerified
        {
            prior.trust = TrustLevel::Quarantined;
        }
        self.priors.insert(prior.id, prior);
        Ok(())
    }

    /// Borrows a prior by ID.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&ExternalPrior> {
        self.priors.get(&id)
    }

    /// Iterates over all non-quarantined priors in deterministic ID order.
    pub fn active_priors(&self) -> impl Iterator<Item = &ExternalPrior> {
        self.priors
            .values()
            .filter(|p| p.trust != TrustLevel::Quarantined)
    }

    /// Demotes all verified priors bound to an older `app_version_sha256` to [`TrustLevel::StaleVerified`].
    pub fn on_binary_hash_changed(&mut self, new_sha256: &str) -> usize {
        let mut demoted = 0usize;
        for prior in self.priors.values_mut() {
            if prior.trust >= TrustLevel::ObservedSurface
                && !prior
                    .provenance
                    .app_version_sha256
                    .eq_ignore_ascii_case(new_sha256)
            {
                prior.trust = TrustLevel::StaleVerified;
                demoted += 1;
            }
        }
        demoted
    }

    /// Records live evidence (`matched == true` promotes; `matched == false` quarantines and may
    /// cascade-quarantine the entire `source_id` once `contradictions >= SOURCE_QUARANTINE_THRESHOLD`).
    pub fn record_evidence(
        &mut self,
        prior_id: u64,
        matched: bool,
        plane: AttachmentPlane,
        current_build_sha256: &str,
    ) -> Result<TrustLevel, String> {
        let source_id = {
            let prior = self
                .priors
                .get_mut(&prior_id)
                .ok_or_else(|| format!("unknown external prior id {prior_id}"))?;
            if matched {
                prior.provenance.confirmations = prior.provenance.confirmations.saturating_add(1);
                prior.provenance.app_version_sha256 = current_build_sha256.to_string();
                let evidence_tier = match plane {
                    AttachmentPlane::Surface => TrustLevel::ObservedSurface,
                    AttachmentPlane::Process => TrustLevel::VerifiedMemory,
                };
                if prior.trust != TrustLevel::Quarantined {
                    prior.trust = match (prior.trust, evidence_tier) {
                        (TrustLevel::ObservedSurface, TrustLevel::VerifiedMemory)
                        | (TrustLevel::VerifiedMemory, TrustLevel::ObservedSurface)
                        | (TrustLevel::CrossPlaneConfirmed, _) => TrustLevel::CrossPlaneConfirmed,
                        (cur, new) if new > cur => new,
                        (cur, _) => cur,
                    };
                }
                return Ok(prior.trust);
            } else {
                prior.provenance.contradictions = prior.provenance.contradictions.saturating_add(1);
                prior.trust = TrustLevel::Quarantined;
                prior.provenance.source_id
            }
        };

        let count = self.source_contradictions.entry(source_id).or_insert(0);
        *count = count.saturating_add(1);
        if *count >= SOURCE_QUARANTINE_THRESHOLD {
            for p in self.priors.values_mut() {
                if p.provenance.source_id == source_id && p.trust <= TrustLevel::StaleVerified {
                    p.trust = TrustLevel::Quarantined;
                }
            }
        }
        Ok(TrustLevel::Quarantined)
    }

    /// Computes a deterministic [`PriorStoreAuditSummary`].
    #[must_use]
    pub fn summary(&self) -> PriorStoreAuditSummary {
        let mut quarantined_count = 0usize;
        let mut unverified_or_stale_count = 0usize;
        let mut verified_count = 0usize;
        for p in self.priors.values() {
            match p.trust {
                TrustLevel::Quarantined => quarantined_count += 1,
                TrustLevel::ExternalPrior | TrustLevel::StaleVerified => {
                    unverified_or_stale_count += 1
                }
                TrustLevel::ObservedSurface
                | TrustLevel::VerifiedMemory
                | TrustLevel::CrossPlaneConfirmed => verified_count += 1,
            }
        }
        let quarantined_sources = self
            .source_contradictions
            .iter()
            .filter_map(|(&src, &cnt)| (cnt >= SOURCE_QUARANTINE_THRESHOLD).then_some(src))
            .collect();
        PriorStoreAuditSummary {
            total_priors: self.priors.len(),
            quarantined_count,
            unverified_or_stale_count,
            verified_count,
            quarantined_sources,
        }
    }
}

/// Typed `MasterRegistry` capability auditing a slice of [`ExternalPrior`]s.
pub struct AuditExternalPriors;

impl Capability for AuditExternalPriors {
    const ID: &'static str = "core.epistemic.external-priors";
    type Request<'a> = &'a ExternalPriorStore;
    type Response = PriorStoreAuditSummary;
}

/// Stateless [`CapabilityProvider`] for [`AuditExternalPriors`].
#[derive(Debug, Default, Clone, Copy)]
pub struct ExternalPriorAuditor;

impl CapabilityProvider<AuditExternalPriors> for ExternalPriorAuditor {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, store: &ExternalPriorStore) -> PriorStoreAuditSummary {
        store.summary()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA_V1: &str = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";
    const SHA_V2: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn sample_prior(id: u64, source_id: u64, archetype: &str) -> ExternalPrior {
        ExternalPrior {
            id,
            trust: TrustLevel::ExternalPrior,
            provenance: PriorProvenance {
                source_id,
                source_uri: format!("https://wiki.example/source/{source_id}"),
                source_kind: PriorSourceKind::WikiCatalog,
                app_version_sha256: SHA_V1.into(),
                confirmations: 0,
                contradictions: 0,
                ingested_at_ms: 1_000,
            },
            kind: PriorKind::StaticFact {
                target_archetype: archetype.into(),
                component: Some(NativeLabel::parse("reality.tier.boss").expect("label")),
                property_key: Some(
                    NativeLabel::parse("knowledge.prop.element_or_school").expect("label"),
                ),
                property_value: Some(LogicalValue::Text("Balance".into())),
            },
        }
    }

    #[test]
    fn test_trust_precedence_patch_demotion_and_source_cascade_quarantine() {
        assert!(TrustLevel::Quarantined < TrustLevel::ExternalPrior);
        assert!(TrustLevel::ExternalPrior < TrustLevel::StaleVerified);
        assert!(TrustLevel::StaleVerified < TrustLevel::ObservedSurface);
        assert!(TrustLevel::ObservedSurface < TrustLevel::VerifiedMemory);
        assert!(TrustLevel::VerifiedMemory < TrustLevel::CrossPlaneConfirmed);

        let mut store = ExternalPriorStore::new();
        // Source 42 has 4 claims; source 99 has 1 claim.
        store
            .insert(sample_prior(1, 42, "w101:high_loremagus"))
            .unwrap();
        store
            .insert(sample_prior(2, 42, "w101:enemy-variant-924"))
            .unwrap();
        store.insert(sample_prior(3, 42, "w101:krampus")).unwrap();
        store.insert(sample_prior(4, 42, "w101:king_borr")).unwrap();
        store
            .insert(sample_prior(5, 99, "minecraft:creeper"))
            .unwrap();

        // Confirm prior 1 on Surface + Process -> CrossPlaneConfirmed, then patch binary -> StaleVerified.
        assert_eq!(
            store
                .record_evidence(1, true, AttachmentPlane::Surface, SHA_V1)
                .unwrap(),
            TrustLevel::ObservedSurface
        );
        assert_eq!(
            store
                .record_evidence(1, true, AttachmentPlane::Process, SHA_V1)
                .unwrap(),
            TrustLevel::CrossPlaneConfirmed
        );
        assert_eq!(store.on_binary_hash_changed(SHA_V2), 1);
        assert_eq!(store.get(1).unwrap().trust, TrustLevel::StaleVerified);

        // 3 contradictions on source 42 cascade-quarantine remaining unverified prior #1 & #4.
        store
            .record_evidence(2, false, AttachmentPlane::Process, SHA_V2)
            .unwrap();
        store
            .record_evidence(3, false, AttachmentPlane::Surface, SHA_V2)
            .unwrap();
        store
            .record_evidence(4, false, AttachmentPlane::Process, SHA_V2)
            .unwrap();

        let sum = store.summary();
        assert_eq!(sum.quarantined_sources, alloc::vec![42]);
        assert_eq!(store.get(1).unwrap().trust, TrustLevel::Quarantined);
        assert_eq!(store.get(5).unwrap().trust, TrustLevel::ExternalPrior);
    }
}
