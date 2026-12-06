#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `skeleton_autofill`: Canonical pure-Rust offline demo-to-skeleton `Candidate` generator
//! and knowledge-index binder (`PROP-AUTOFILL-RUST-01`, absorbing `PROP-AUTOFILL-01`,
//! `PROP-DEMO-TRACE-BRIDGE-01`, and `PROP-KNOWLEDGE-BIND-01`).
//!
//! Consumes either:
//! 1. Native [`GenericDemonstrationTrace`] + [`SkeletonAutofillMeta`],
//! 2. Synchronized JSONL session lines (`PROP-DEMO-TRACE-BRIDGE-01`), or
//! 3. The `schemaVersion = 1` JSON trace envelope of the retired Python tool (removed 2026-12-02; its outputs are recorded in `tests/fixtures/autofill-python-oracle.jsonl`).
//!
//! Emits strictly `Candidate`-status [`SkeletonAutofillPatch`] payloads and stages proposed
//! workspace artifacts in memory as a FIPS 180-4 SHA-256 [`CandidatePatchSet`]
//! (`virtual_patch.rs`). Never mutates on-disk manifests or promotes anything to `Verified`.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.autofill.from-demonstration",
        inputs: &["demonstration-trace", "knowledge-snapshot"],
        outputs: &["candidate-patch", "repeated-pairs"],
        subscribes: &[crate::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adapter_manifest::normalize_input_token;
use crate::classic_ml::{mine_repeated_subdecks, MinedSkillRule};
use crate::knowledge_index::{
    KnowledgeEntityRecord, KnowledgeRelationshipRecord, KnowledgeRevisionIndex,
};
use crate::mimicry::{GenericDemoSample, GenericDemonstrationTrace, ObservationSnapshot};
use crate::steering::Pose2D;
use crate::virtual_patch::{
    sha256_hex, CandidateHunkSpec, CandidatePatchSet, PatchProvenance, VirtualPatchError,
};
use crate::InputEvent;

/// Supported trace/patch schema version.
pub const AUTOFILL_SCHEMA_VERSION: u32 = 1;
/// Canonical Rust autofill tool version.
pub const AUTOFILL_TOOL_VERSION: u32 = 1;

const ALLOWED_SENSOR_KINDS: &[&str] = &[
    "ocr_region",
    "bar_gauge",
    "template_match",
    "audio_cue",
    "adapter_hook",
];

/// Fail-closed validation error returned when a trace or knowledge snapshot violates the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutofillError(pub String);

impl core::fmt::Display for AutofillError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Per-sample side-channel metadata paired with [`GenericDemonstrationTrace`] samples.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SampleAutofillMeta {
    /// Optional explicit semantic action label (`Jump`, `OpenInventory`, etc.).
    pub intent: Option<String>,
    /// Optional deck/segment identifier grouping contiguous actions.
    pub deck_id: Option<String>,
    /// Optional explicit normalized token (`SPACE`, `MOUSE_RIGHT`) overriding raw key code lookup.
    pub token_override: Option<String>,
    /// Observed entity display names in this frame (`Creeper`, `Lost Soul`).
    pub entities: Vec<String>,
    /// Candidate sensor specifications observed on this frame.
    pub sensors: Vec<AutofillSensorSpecInput>,
}

/// Top-level side-channel metadata accompanying a [`GenericDemonstrationTrace`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkeletonAutofillMeta {
    /// Target workspace/game identifier (`minecraft`, `w101`).
    pub game_id: String,
    /// Pinned pack revision (`mc-demo-v1`).
    pub pack_revision: String,
    /// Per-sample metadata aligned by index with `trace.samples`.
    pub sample_meta: Vec<SampleAutofillMeta>,
}

/// Raw sensor specification attached to an observation sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillSensorSpecInput {
    /// Target fact identifier (`vital.health_ratio`).
    pub fact_id: String,
    /// Sensor reader kind (`bar_gauge`, `ocr_region`, `template_match`, `audio_cue`, `adapter_hook`).
    pub kind: String,
    /// Calibration ROI key (`hud.hearts`).
    pub roi_key: String,
    /// Gauge orientation (`horizontal` default for `bar_gauge`).
    #[serde(default = "default_horizontal")]
    pub orientation: String,
    /// Optional minimum confidence in `(0.0, 1.0]`.
    #[serde(default)]
    pub min_confidence: Option<f64>,
}

fn default_horizontal() -> String {
    "horizontal".to_string()
}

/// Candidate control binding emitted by autofill (`status` is unconditionally `"Candidate"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillBindingCandidate {
    /// Semantic action name (`MoveForward`, `Interact`, `Jump`).
    pub semantic_action: String,
    /// Input family (`"key"` or `"mouse"`).
    pub input_kind: String,
    /// Canonical input token (`"W"`, `"SPACE"`, `"MOUSE_RIGHT"`).
    pub input_token: String,
    /// Always `"Candidate"`.
    pub status: String,
    /// Initial candidate revision (`1`).
    pub revision: u32,
    /// Empirical provenance tag (`"EmpiricalDemo"`).
    pub provenance: String,
    /// Number of supporting observations in the trace.
    pub occurrences: usize,
    /// Sorted unique evidence notes (`pose-delta-after-hold`, `labelled-demo`, etc.).
    pub evidence_notes: Vec<String>,
    /// Sorted unique deck IDs referencing this binding.
    pub dependent_cards: Vec<String>,
}

/// Candidate sensor binding emitted by autofill (`status` is unconditionally `"Candidate"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillSensorCandidate {
    /// Published fact identifier.
    pub fact_id: String,
    /// Validated sensor kind.
    pub kind: String,
    /// Target ROI key.
    pub roi_key: String,
    /// Orientation (`"horizontal"`/`"vertical"` for `bar_gauge`, `""` otherwise).
    pub orientation: String,
    /// Always `"Candidate"`.
    pub status: String,
    /// Empirical provenance tag (`"EmpiricalDemo"`).
    pub provenance: String,
    /// Optional rounded confidence threshold in `(0.0, 1.0]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_confidence: Option<f64>,
}

/// Single step entry inside an autofilled starter deck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillDeckEntry {
    /// Deterministic step ID (`<digest>.<1-based-index>`).
    pub entry_id: String,
    /// Human-readable label.
    pub label: String,
    /// Semantic leaf action identifier.
    pub leaf_action_id: String,
    /// Nominal cost units (`2` for `MoveForward`, `1` otherwise).
    pub cost_units: u32,
}

/// Candidate starter deck mined from repeated action sequences (`>= min_occurrences`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillDeckCandidate {
    /// Deterministic deck ID (`deck.auto.<8hex>`).
    pub deck_id: String,
    /// Human-readable sequence title.
    pub title: String,
    /// Always `"Candidate"`.
    pub status: String,
    /// Empirical provenance tag (`"EmpiricalDemo"`).
    pub provenance: String,
    /// Observed repetition count across trace segments.
    pub occurrences: usize,
    /// Ordered leaf action entries.
    pub entries: Vec<AutofillDeckEntry>,
}

/// Candidate bundle grouping bindings, sensors, and decks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillCandidatesBundle {
    /// Sorted candidate control bindings.
    pub bindings: Vec<AutofillBindingCandidate>,
    /// Sorted candidate sensors.
    pub sensors: Vec<AutofillSensorCandidate>,
    /// Sorted candidate starter decks.
    pub decks: Vec<AutofillDeckCandidate>,
}

/// Outgoing relationship attached to a bound knowledge entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundEntityRelationship {
    /// Subject entity ID.
    pub subject_entity_id: String,
    /// Relationship predicate (`effective_against`, `uses`, `requires`, etc.).
    pub type_id: String,
    /// Object entity ID.
    pub object_entity_id: String,
}

/// Resolved entity from [`KnowledgeRevisionIndex`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundKnowledgeEntity {
    /// Canonical entity ID (`mc.creeper`).
    pub entity_id: String,
    /// Canonical display name (`Creeper`).
    pub display_name: String,
    /// Sorted outgoing relationships.
    pub relationships: Vec<BoundEntityRelationship>,
}

/// Unresolved entity observation with explicit reason (`"unknown-entity"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnboundKnowledgeEntity {
    /// Raw observed entity string.
    pub entity: String,
    /// Fail-closed reason (`"unknown-entity"`).
    pub reason: String,
}

/// Knowledge resolution section of [`SkeletonAutofillPatch`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutofillKnowledgeReport {
    /// Bound entities found in [`KnowledgeRevisionIndex`].
    pub entities: Vec<BoundKnowledgeEntity>,
    /// Observed entities absent from [`KnowledgeRevisionIndex`].
    pub unbound: Vec<UnboundKnowledgeEntity>,
}

/// Complete Candidate-only autofill output in the schema v1 of the retired Python tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkeletonAutofillPatch {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Generator identifier (`"skeleton_autofill"`).
    pub tool: String,
    /// Tool version (`1`).
    pub tool_version: u32,
    /// Target game/workspace slug.
    pub game_id: String,
    /// Pinned pack revision.
    pub pack_revision: String,
    /// Session name / ID.
    pub session: String,
    /// 16-hex prefix of canonical trace SHA-256 digest.
    pub source_trace_sha256_prefix: String,
    /// Discovered Candidate bindings, sensors, and decks.
    pub candidates: AutofillCandidatesBundle,
    /// Knowledge lookup bindings and explicit `unbound` entries.
    pub knowledge: AutofillKnowledgeReport,
    /// Candidate shared steps: action pairs repeated anywhere in the trace, across decks. Not
    /// part of the serialized v1 patch; the onboard report carries it.
    #[serde(skip)]
    pub repeated_sequences: Vec<MinedSkillRule>,
    /// Immutable safety boundary reminders.
    pub limits: Vec<String>,
}

fn require_non_empty(val: &str, label: &str) -> Result<String, AutofillError> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(AutofillError(format!("{label} must be a non-empty string")));
    }
    Ok(trimmed.to_string())
}

fn mouse_button_token(button: u8) -> String {
    match button {
        1 => "MOUSE_LEFT".to_string(),
        2 => "MOUSE_RIGHT".to_string(),
        3 => "MOUSE_MIDDLE".to_string(),
        other => format!("MOUSE_{other}"),
    }
}

fn key_code_token(key_code: u32, override_tok: Option<&str>) -> Result<String, AutofillError> {
    if let Some(tok) = override_tok {
        let trimmed = require_non_empty(tok, "event.token")?;
        return Ok(normalize_input_token("key", &trimmed)
            .map(ToString::to_string)
            .unwrap_or(trimmed));
    }
    let raw = key_code.to_string();
    Ok(normalize_input_token("key", &raw)
        .map(ToString::to_string)
        .unwrap_or(raw))
}

#[derive(Default)]
struct BindingAccumulator {
    occurrences: usize,
    notes: BTreeSet<String>,
    cards: BTreeSet<String>,
}

/// Discovers `Candidate` bindings, sensors, repeated decks, and knowledge bindings from a
/// native [`GenericDemonstrationTrace`] + [`SkeletonAutofillMeta`].
pub fn build_autofill_patch_from_trace(
    trace: &GenericDemonstrationTrace,
    meta: &SkeletonAutofillMeta,
    knowledge: Option<&KnowledgeRevisionIndex>,
    min_occurrences: usize,
) -> Result<SkeletonAutofillPatch, AutofillError> {
    if min_occurrences < 1 {
        return Err(AutofillError("min_occurrences must be >= 1".to_string()));
    }
    let game_id = require_non_empty(&meta.game_id, "trace.gameId")?;
    let pack_revision = require_non_empty(&meta.pack_revision, "trace.packRevision")?;
    if trace.samples.is_empty() {
        return Err(AutofillError(
            "trace.samples must be a non-empty list".to_string(),
        ));
    }

    let canonical_bytes = serde_json::to_vec(&(trace, meta))
        .map_err(|e| AutofillError(format!("trace canonical serialize: {e}")))?;
    let full_hash = sha256_hex(&canonical_bytes);
    let source_prefix = full_hash[..16].to_string();

    build_patch_core(
        &game_id,
        &pack_revision,
        &trace.session_name,
        &source_prefix,
        &trace.samples,
        &meta.sample_meta,
        knowledge,
        min_occurrences,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_patch_core(
    game_id: &str,
    pack_revision: &str,
    session: &str,
    source_prefix: &str,
    samples: &[GenericDemoSample],
    sample_meta: &[SampleAutofillMeta],
    knowledge: Option<&KnowledgeRevisionIndex>,
    min_occurrences: usize,
) -> Result<SkeletonAutofillPatch, AutofillError> {
    let mut binding_map: BTreeMap<(String, String, String), BindingAccumulator> = BTreeMap::new();
    let mut ordered_actions: Vec<(String, String)> = Vec::new();
    let mut active_key: Option<(String, ObservationSnapshot)> = None;
    let mut sensor_map: BTreeMap<String, AutofillSensorCandidate> = BTreeMap::new();
    let mut observed_entities: Vec<String> = Vec::new();

    let empty_meta = SampleAutofillMeta::default();

    let mut record_binding =
        |action: &str, kind: &str, token: &str, note: &str, deck: Option<&str>| {
            let entry = binding_map
                .entry((action.to_string(), kind.to_string(), token.to_string()))
                .or_default();
            entry.occurrences += 1;
            entry.notes.insert(note.to_string());
            if let Some(d) = deck {
                if !d.is_empty() {
                    entry.cards.insert(d.to_string());
                }
            }
        };

    for (idx, sample) in samples.iter().enumerate() {
        let sm = sample_meta.get(idx).unwrap_or(&empty_meta);
        let deck = sm
            .deck_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let intent = sm
            .intent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        for ent in &sm.entities {
            if !ent.trim().is_empty() {
                observed_entities.push(ent.clone());
            }
        }

        for spec in &sm.sensors {
            let fact_id = require_non_empty(&spec.fact_id, "sensor.factId")?;
            let roi_key = require_non_empty(&spec.roi_key, "sensor.roiKey")?;
            let kind = require_non_empty(&spec.kind, "sensor.kind")?;
            if !ALLOWED_SENSOR_KINDS.contains(&kind.as_str()) {
                return Err(AutofillError(format!("unsupported sensor kind '{kind}'")));
            }
            let orientation_in = require_non_empty(&spec.orientation, "sensor.orientation")?;
            let rounded_conf = match spec.min_confidence {
                Some(c) => {
                    if !c.is_finite() || c <= 0.0 || c > 1.0 {
                        return Err(AutofillError(
                            "sensor.minConfidence must be in (0, 1]".to_string(),
                        ));
                    }
                    Some((c * 10_000.0).round() / 10_000.0)
                }
                None => None,
            };
            sensor_map.insert(
                fact_id.clone(),
                AutofillSensorCandidate {
                    fact_id,
                    orientation: if kind == "bar_gauge" {
                        orientation_in
                    } else {
                        String::new()
                    },
                    kind,
                    roi_key,
                    status: "Candidate".to_string(),
                    provenance: "EmpiricalDemo".to_string(),
                    min_confidence: rounded_conf,
                },
            );
        }

        match &sample.event {
            InputEvent::KeyDown { key_code } => {
                let token = key_code_token(*key_code, sm.token_override.as_deref())?;
                if let Some(act) = intent {
                    record_binding(act, "key", &token, "labelled-demo", deck);
                    ordered_actions.push((act.to_string(), deck.unwrap_or("").to_string()));
                }
                active_key = Some((token, sample.observation.clone()));
            }
            InputEvent::KeyUp { key_code } => {
                let token = key_code_token(*key_code, sm.token_override.as_deref())?;
                if let Some((ref down_tok, ref start_obs)) = active_key {
                    if down_tok == &token {
                        let moved = match (start_obs.pose, sample.observation.pose) {
                            (Some(a), Some(b)) => {
                                let dx = b.x - a.x;
                                let dy = b.y - a.y;
                                (dx * dx + dy * dy) > 1.0
                            }
                            _ => false,
                        };
                        let start_prompt = start_obs
                            .prompt_text
                            .as_deref()
                            .map(str::trim)
                            .unwrap_or("");
                        let end_prompt = sample
                            .observation
                            .prompt_text
                            .as_deref()
                            .map(str::trim)
                            .unwrap_or("");
                        let appeared = !end_prompt.is_empty() && start_prompt.is_empty();

                        if let Some(act) = intent {
                            record_binding(act, "key", &token, "labelled-demo", deck);
                            ordered_actions.push((act.to_string(), deck.unwrap_or("").to_string()));
                        } else if moved {
                            record_binding(
                                "MoveForward",
                                "key",
                                &token,
                                "pose-delta-after-hold",
                                deck,
                            );
                            ordered_actions
                                .push(("MoveForward".to_string(), deck.unwrap_or("").to_string()));
                        } else if appeared {
                            record_binding(
                                "MoveForward",
                                "key",
                                &token,
                                "prompt-appeared-after-hold",
                                deck,
                            );
                            ordered_actions
                                .push(("MoveForward".to_string(), deck.unwrap_or("").to_string()));
                        }
                        active_key = None;
                    }
                }
            }
            InputEvent::MouseClick { button, .. } | InputEvent::MouseDown { button } => {
                let token = if let Some(tok) = sm.token_override.as_deref() {
                    require_non_empty(tok, "event.token")?
                } else {
                    mouse_button_token(*button)
                };
                let prompt = sample
                    .observation
                    .prompt_text
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("");
                if let Some(act) = intent {
                    record_binding(act, "mouse", &token, "labelled-demo", deck);
                    ordered_actions.push((act.to_string(), deck.unwrap_or("").to_string()));
                } else if !prompt.is_empty() {
                    record_binding("Interact", "mouse", &token, "click-on-visible-prompt", deck);
                    ordered_actions.push(("Interact".to_string(), deck.unwrap_or("").to_string()));
                }
            }
            InputEvent::MouseUp { .. } => {}
            _ => {
                return Err(AutofillError(
                    "unsupported InputEvent variant in autofill trace".to_string(),
                ));
            }
        }
    }

    let bindings: Vec<AutofillBindingCandidate> = binding_map
        .into_iter()
        .map(
            |((semantic_action, input_kind, input_token), acc)| AutofillBindingCandidate {
                semantic_action,
                input_kind,
                input_token,
                status: "Candidate".to_string(),
                revision: 1,
                provenance: "EmpiricalDemo".to_string(),
                occurrences: acc.occurrences,
                evidence_notes: acc.notes.into_iter().collect(),
                dependent_cards: acc.cards.into_iter().collect(),
            },
        )
        .collect();

    let sensors: Vec<AutofillSensorCandidate> = sensor_map.into_values().collect();
    let decks = discover_repeated_decks(&ordered_actions, min_occurrences);
    let action_trace: Vec<&str> = ordered_actions.iter().map(|(a, _)| a.as_str()).collect();
    let repeated_sequences = mine_repeated_subdecks(&action_trace, min_occurrences);
    let knowledge_report = match knowledge {
        Some(idx) => bind_entities_with_index(idx, &observed_entities),
        None => AutofillKnowledgeReport::default(),
    };

    Ok(SkeletonAutofillPatch {
        schema_version: AUTOFILL_SCHEMA_VERSION,
        tool: "skeleton_autofill".to_string(),
        tool_version: AUTOFILL_TOOL_VERSION,
        game_id: game_id.to_string(),
        pack_revision: pack_revision.to_string(),
        session: session.to_string(),
        source_trace_sha256_prefix: source_prefix.to_string(),
        candidates: AutofillCandidatesBundle {
            bindings,
            sensors,
            decks,
        },
        knowledge: knowledge_report,
        repeated_sequences,
        limits: vec![
            "all entries are Candidate".to_string(),
            "source manifest and calibration files are never modified".to_string(),
            "offline replay verification is required before promotion".to_string(),
        ],
    })
}

/// Mines repeated multi-step action sequences (`>= min_occurrences`) collapsing consecutive repeats.
#[must_use]
pub fn discover_repeated_decks(
    ordered_actions: &[(String, String)],
    min_occurrences: usize,
) -> Vec<AutofillDeckCandidate> {
    let mut sequence_counts: BTreeMap<Vec<String>, usize> = BTreeMap::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_deck = String::new();

    let flush = |cur: &mut Vec<String>, map: &mut BTreeMap<Vec<String>, usize>| {
        if cur.len() >= 2 {
            *map.entry(cur.clone()).or_insert(0) += 1;
        }
        cur.clear();
    };

    for (action, deck) in ordered_actions {
        if action.is_empty() {
            continue;
        }
        if deck != &current_deck && !current.is_empty() {
            flush(&mut current, &mut sequence_counts);
        }
        current_deck.clone_from(deck);
        if current.last().is_some_and(|last| last == action) {
            continue;
        }
        current.push(action.clone());
    }
    flush(&mut current, &mut sequence_counts);

    let mut decks = Vec::new();
    for (actions, occurrences) in sequence_counts {
        if occurrences < min_occurrences {
            continue;
        }
        let joined = actions.join("|");
        let digest = &sha256_hex(joined.as_bytes())[..8];
        let entries = actions
            .iter()
            .enumerate()
            .map(|(i, act)| AutofillDeckEntry {
                entry_id: format!("{digest}.{}", i + 1),
                label: act.clone(),
                leaf_action_id: act.clone(),
                cost_units: if act == "MoveForward" { 2 } else { 1 },
            })
            .collect();
        decks.push(AutofillDeckCandidate {
            deck_id: format!("deck.auto.{digest}"),
            title: format!("Learned sequence: {}", actions.join(" -> ")),
            status: "Candidate".to_string(),
            provenance: "EmpiricalDemo".to_string(),
            occurrences,
            entries,
        });
    }
    decks
}

/// Resolves observed entity display names against [`KnowledgeRevisionIndex`], reporting unknown
/// names explicitly rather than guessing.
#[must_use]
pub fn bind_entities_with_index(
    index: &KnowledgeRevisionIndex,
    observed_entities: &[String],
) -> AutofillKnowledgeReport {
    let unique_sorted: BTreeSet<String> = observed_entities.iter().cloned().collect();
    let mut bound = Vec::new();
    let mut unbound = Vec::new();

    for raw_name in unique_sorted {
        let lookup_key = raw_name.trim();
        if let Some(entity) = index.borrow_by_name(lookup_key) {
            let mut rels: Vec<BoundEntityRelationship> = index
                .borrow_outgoing(&entity.entity_id)
                .iter()
                .map(|r| BoundEntityRelationship {
                    subject_entity_id: r.subject_entity_id.clone(),
                    type_id: r.relation_type.clone(),
                    object_entity_id: r.object_entity_id.clone(),
                })
                .collect();
            rels.sort_by(|a, b| {
                a.type_id
                    .cmp(&b.type_id)
                    .then_with(|| a.object_entity_id.cmp(&b.object_entity_id))
            });
            bound.push(BoundKnowledgeEntity {
                entity_id: entity.entity_id.clone(),
                display_name: entity.display_name.clone(),
                relationships: rels,
            });
        } else {
            unbound.push(UnboundKnowledgeEntity {
                entity: raw_name,
                reason: "unknown-entity".to_string(),
            });
        }
    }

    AutofillKnowledgeReport {
        entities: bound,
        unbound,
    }
}

/// Parses a JSON knowledge snapshot (`{"entities": [...], "relationships": [...]}`) into a
/// [`KnowledgeRevisionIndex`].
pub fn parse_knowledge_snapshot_json(
    knowledge_json: &str,
    game_id: &str,
    pack_revision: &str,
) -> Result<KnowledgeRevisionIndex, AutofillError> {
    let root: Value = serde_json::from_str(knowledge_json)
        .map_err(|e| AutofillError(format!("unreadable knowledge snapshot: {e}")))?;
    parse_knowledge_snapshot_value(&root, game_id, pack_revision)
}

/// Parses a `serde_json::Value` knowledge snapshot into a [`KnowledgeRevisionIndex`].
pub fn parse_knowledge_snapshot_value(
    root: &Value,
    game_id: &str,
    pack_revision: &str,
) -> Result<KnowledgeRevisionIndex, AutofillError> {
    let obj = root
        .as_object()
        .ok_or_else(|| AutofillError("knowledge snapshot must be a JSON object".to_string()))?;
    let empty_vec = Vec::new();
    let entities_val = match obj.get("entities") {
        Some(v) => v.as_array().ok_or_else(|| {
            AutofillError("knowledge snapshot needs entity and relationship lists".to_string())
        })?,
        None => &empty_vec,
    };
    let rels_val = match obj.get("relationships") {
        Some(v) => v.as_array().ok_or_else(|| {
            AutofillError("knowledge snapshot needs entity and relationship lists".to_string())
        })?,
        None => &empty_vec,
    };

    let mut entities = Vec::with_capacity(entities_val.len());
    for ent in entities_val {
        let eobj = ent
            .as_object()
            .ok_or_else(|| AutofillError("knowledge entity must be an object".to_string()))?;
        let display_name = require_non_empty(
            eobj.get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(""),
            "entity.displayName",
        )?;
        let entity_id = require_non_empty(
            eobj.get("entityId").and_then(Value::as_str).unwrap_or(""),
            "entity.entityId",
        )?;
        let domain_id = eobj
            .get("domainId")
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_string();
        let kind = eobj
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("other")
            .to_string();
        entities.push(KnowledgeEntityRecord {
            entity_id,
            domain_id,
            kind,
            display_name,
            attributes: BTreeMap::new(),
        });
    }

    let mut relationships = Vec::with_capacity(rels_val.len());
    for (idx, rel) in rels_val.iter().enumerate() {
        let robj = rel
            .as_object()
            .ok_or_else(|| AutofillError("knowledge relationship must be an object".to_string()))?;
        let subject_entity_id = require_non_empty(
            robj.get("subjectEntityId")
                .and_then(Value::as_str)
                .unwrap_or(""),
            "relationship.subjectEntityId",
        )?;
        let relation_type = robj
            .get("typeId")
            .or_else(|| robj.get("relationType"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let object_entity_id = robj
            .get("objectEntityId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        relationships.push(KnowledgeRelationshipRecord {
            relationship_id: format!("rel.{idx}"),
            subject_entity_id,
            relation_type,
            object_entity_id,
        });
    }

    Ok(KnowledgeRevisionIndex::build(
        game_id,
        pack_revision,
        entities,
        relationships,
    ))
}

/// Parses a `schemaVersion = 1` JSON trace object (the retired Python tool's envelope) into
/// `(`[`GenericDemonstrationTrace`]`, `[`SkeletonAutofillMeta`]`, source_sha256_prefix)`.
pub fn parse_trace_envelope_value(
    root: &Value,
) -> Result<(GenericDemonstrationTrace, SkeletonAutofillMeta, String), AutofillError> {
    let obj = root
        .as_object()
        .ok_or_else(|| AutofillError("trace must be a JSON object".to_string()))?;
    let schema = obj.get("schemaVersion").and_then(Value::as_u64);
    if schema != Some(u64::from(AUTOFILL_SCHEMA_VERSION)) {
        return Err(AutofillError(format!(
            "trace schemaVersion must be {AUTOFILL_SCHEMA_VERSION}"
        )));
    }
    let game_id = require_non_empty(
        obj.get("gameId").and_then(Value::as_str).unwrap_or(""),
        "trace.gameId",
    )?;
    let pack_revision = require_non_empty(
        obj.get("packRevision")
            .and_then(Value::as_str)
            .unwrap_or(""),
        "trace.packRevision",
    )?;
    let session = obj
        .get("session")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let samples_arr = obj
        .get("samples")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| AutofillError("trace.samples must be a non-empty list".to_string()))?;

    let mut trace = GenericDemonstrationTrace::new(&session);
    let mut sample_meta = Vec::with_capacity(samples_arr.len());

    for (idx, item) in samples_arr.iter().enumerate() {
        let (demo_sample, meta_item) = parse_single_sample_value(item, idx)?;
        trace.samples.push(demo_sample);
        sample_meta.push(meta_item);
    }

    let canonical = serde_json::to_string(root)
        .map_err(|e| AutofillError(format!("canonical trace serialize: {e}")))?;
    let prefix = sha256_hex(canonical.as_bytes())[..16].to_string();

    Ok((
        trace,
        SkeletonAutofillMeta {
            game_id,
            pack_revision,
            sample_meta,
        },
        prefix,
    ))
}

fn parse_single_sample_value(
    item: &Value,
    idx: usize,
) -> Result<(GenericDemoSample, SampleAutofillMeta), AutofillError> {
    let sobj = item
        .as_object()
        .ok_or_else(|| AutofillError(format!("sample[{idx}] must be an object")))?;
    let ev = sobj
        .get("event")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            AutofillError(format!("sample[{idx}] needs event and observation objects"))
        })?;
    let obs = sobj
        .get("observation")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            AutofillError(format!("sample[{idx}] needs event and observation objects"))
        })?;

    let ev_type = require_non_empty(
        ev.get("type").and_then(Value::as_str).unwrap_or(""),
        &format!("sample[{idx}].event.type"),
    )?;

    let (input_event, token_override) = match ev_type.as_str() {
        "keyDown" | "keyUp" => {
            let tok = require_non_empty(
                ev.get("token").and_then(Value::as_str).unwrap_or(""),
                "event.token",
            )?;
            let ev_enum = if ev_type == "keyDown" {
                InputEvent::KeyDown { key_code: 0 }
            } else {
                InputEvent::KeyUp { key_code: 0 }
            };
            (ev_enum, Some(tok))
        }
        "mouseClick" | "mouseDown" | "mouseUp" => {
            let (btn, tok_opt) = if let Some(tok_val) = ev.get("token") {
                let tok = require_non_empty(tok_val.as_str().unwrap_or(""), "event.token")?;
                (0u8, Some(tok))
            } else if let Some(b_u64) = ev.get("button").and_then(Value::as_u64) {
                let b = u8::try_from(b_u64).unwrap_or(255);
                (b, Some(mouse_button_token(b)))
            } else {
                return Err(AutofillError(
                    "mouse event needs token or integer button".to_string(),
                ));
            };
            let ev_enum = match ev_type.as_str() {
                "mouseClick" => InputEvent::MouseClick {
                    button: btn,
                    x: 0,
                    y: 0,
                },
                "mouseDown" => InputEvent::MouseDown { button: btn },
                _ => InputEvent::MouseUp { button: btn },
            };
            (ev_enum, tok_opt)
        }
        other => {
            return Err(AutofillError(format!("unsupported event type '{other}'")));
        }
    };

    let t_ms = sobj.get("tMs").and_then(Value::as_f64).unwrap_or(0.0);
    let pose = obs.get("pose").and_then(Value::as_object).and_then(|p| {
        match (p.get("x")?.as_f64(), p.get("y")?.as_f64()) {
            (Some(x), Some(y)) => Some(Pose2D::new(
                x,
                y,
                p.get("yaw").and_then(Value::as_f64).unwrap_or(0.0),
            )),
            _ => None,
        }
    });
    let prompt_text = obs
        .get("promptText")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut sensors = Vec::new();
    if let Some(s_val) = obs.get("sensors") {
        let s_arr = s_val.as_array().ok_or_else(|| {
            AutofillError(format!("sample[{idx}].observation.sensors must be a list"))
        })?;
        for raw_spec in s_arr {
            let sp = raw_spec.as_object().ok_or_else(|| {
                AutofillError(format!("sample[{idx}] sensor spec must be an object"))
            })?;
            let fact_id = require_non_empty(
                sp.get("factId").and_then(Value::as_str).unwrap_or(""),
                "sensor.factId",
            )?;
            let roi_key = require_non_empty(
                sp.get("roiKey").and_then(Value::as_str).unwrap_or(""),
                "sensor.roiKey",
            )?;
            let kind = require_non_empty(
                sp.get("kind").and_then(Value::as_str).unwrap_or(""),
                "sensor.kind",
            )?;
            let orientation = match sp.get("orientation") {
                Some(v) => require_non_empty(v.as_str().unwrap_or(""), "sensor.orientation")?,
                None => "horizontal".to_string(),
            };
            let min_confidence = match sp.get("minConfidence") {
                Some(Value::Null) | None => None,
                Some(v) => Some(v.as_f64().ok_or_else(|| {
                    AutofillError("sensor.minConfidence must be in (0, 1]".to_string())
                })?),
            };
            sensors.push(AutofillSensorSpecInput {
                fact_id,
                kind,
                roi_key,
                orientation,
                min_confidence,
            });
        }
    }

    let mut entities = Vec::new();
    if let Some(ent_arr) = obs.get("entities").and_then(Value::as_array) {
        for ent in ent_arr {
            if let Some(s) = ent.as_str() {
                if !s.trim().is_empty() {
                    entities.push(s.to_string());
                }
            }
        }
    }

    let deck_id = sobj
        .get("deckId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let intent = ev
        .get("intent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    Ok((
        GenericDemoSample {
            timestamp_ms: t_ms,
            event: input_event,
            observation: ObservationSnapshot {
                timestamp_ms: t_ms,
                pose,
                prompt_text,
                ..ObservationSnapshot::default()
            },
        },
        SampleAutofillMeta {
            intent,
            deck_id,
            token_override,
            entities,
            sensors,
        },
    ))
}

/// Bridges a JSONL `record-session` stream (`PROP-DEMO-TRACE-BRIDGE-01`, one sample JSON object
/// per line) into the canonical autofill trace format.
pub fn parse_jsonl_demo_session(
    jsonl: &str,
    game_id: &str,
    pack_revision: &str,
    session_id: &str,
) -> Result<(GenericDemonstrationTrace, SkeletonAutofillMeta), AutofillError> {
    let game_id = require_non_empty(game_id, "gameId")?;
    let pack_revision = require_non_empty(pack_revision, "packRevision")?;
    let mut trace = GenericDemonstrationTrace::new(session_id);
    let mut sample_meta = Vec::new();

    for (idx, line) in jsonl.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let val: Value = serde_json::from_str(line)
            .map_err(|e| AutofillError(format!("invalid JSONL line {idx}: {e}")))?;
        let (sample, meta) = parse_single_sample_value(&val, idx)?;
        trace.samples.push(sample);
        sample_meta.push(meta);
    }
    if trace.samples.is_empty() {
        return Err(AutofillError(
            "JSONL demo session contained zero samples".to_string(),
        ));
    }
    Ok((
        trace,
        SkeletonAutofillMeta {
            game_id,
            pack_revision,
            sample_meta,
        },
    ))
}

/// Builds a [`SkeletonAutofillPatch`] directly from a JSON trace envelope and optional JSON
/// knowledge snapshot or pre-built [`KnowledgeRevisionIndex`].
pub fn build_autofill_patch_from_json(
    trace_json: &str,
    knowledge_json: Option<&str>,
    knowledge_index: Option<&KnowledgeRevisionIndex>,
    min_occurrences: usize,
) -> Result<SkeletonAutofillPatch, AutofillError> {
    if min_occurrences < 1 {
        return Err(AutofillError("min_occurrences must be >= 1".to_string()));
    }
    let root: Value = serde_json::from_str(trace_json)
        .map_err(|e| AutofillError(format!("unreadable trace: {e}")))?;
    let (trace, meta, prefix) = parse_trace_envelope_value(&root)?;

    let parsed_idx = match knowledge_json {
        Some(kjson) => Some(parse_knowledge_snapshot_json(
            kjson,
            &meta.game_id,
            &meta.pack_revision,
        )?),
        None => None,
    };
    let effective_idx = knowledge_index.or(parsed_idx.as_ref());

    build_patch_core(
        &meta.game_id,
        &meta.pack_revision,
        &trace.session_name,
        &prefix,
        &trace.samples,
        &meta.sample_meta,
        effective_idx,
        min_occurrences,
    )
}

/// Stages a [`SkeletonAutofillPatch`] into a digest-sealed [`CandidatePatchSet`] (`virtual_patch.rs`)
/// targeting `games/<gameId>/autofill-candidates.json` without mutating any disk file.
pub fn stage_autofill_as_virtual_patch_set(
    patch: &SkeletonAutofillPatch,
) -> Result<CandidatePatchSet, VirtualPatchError> {
    let serialized = serde_json::to_string_pretty(patch).unwrap_or_else(|_| "{}".to_string());
    let file_path = format!("games/{}/autofill-candidates.json", patch.game_id);
    CandidatePatchSet::build(
        PatchProvenance {
            generator_id: "skeleton_autofill_rust_v1".to_string(),
            source_trace_digest: patch.source_trace_sha256_prefix.clone(),
            target_workspace_slug: patch.game_id.clone(),
        },
        vec![CandidateHunkSpec {
            file_path,
            base_digest: None,
            search_block: String::new(),
            replace_block: format!("{serialized}\n"),
            rationale: format!(
                "Stage Candidate bindings ({}), sensors ({}), and decks ({}) for human review",
                patch.candidates.bindings.len(),
                patch.candidates.sensors.len(),
                patch.candidates.decks.len(),
            ),
        }],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hold_forward_samples() -> Vec<Value> {
        vec![
            json!({
                "tMs": 100,
                "event": {"type": "keyDown", "token": "W"},
                "observation": {"pose": {"x": 0.0, "y": 0.0, "yaw": 0.0}, "promptText": ""},
            }),
            json!({
                "tMs": 600,
                "event": {"type": "keyUp", "token": "W"},
                "observation": {"pose": {"x": 5.0, "y": 0.0, "yaw": 0.0}, "promptText": ""},
            }),
        ]
    }

    #[test]
    fn parity_bind_sensor_deck_and_knowledge_discovery_with_python_oracle() {
        let mut samples = hold_forward_samples();
        samples.push(json!({
            "tMs": 700,
            "deckId": "run-a",
            "event": {"type": "mouseClick", "button": 2},
            "observation": {
                "promptText": "Open Chest",
                "entities": [" creeper ", "Unknown Mob"],
                "sensors": [
                    {"factId": "vital.health_ratio", "kind": "bar_gauge", "roiKey": "hud.hearts"},
                    {"factId": "vital.health_ratio", "kind": "bar_gauge", "roiKey": "hud.hearts"},
                    {"factId": "hud.prompt_text", "kind": "ocr_region", "roiKey": "hud.actionbar"}
                ]
            }
        }));
        samples.push(json!({
            "tMs": 800,
            "deckId": "run-a",
            "event": {"type": "keyDown", "token": "SPACE", "intent": "Jump"},
            "observation": {}
        }));
        samples.push(json!({
            "tMs": 900,
            "deckId": "run-b",
            "event": {"type": "mouseClick", "button": 2},
            "observation": {"promptText": "Open Chest"}
        }));
        samples.push(json!({
            "tMs": 950,
            "deckId": "run-b",
            "event": {"type": "keyDown", "token": "SPACE", "intent": "Jump"},
            "observation": {}
        }));

        let trace_json = json!({
            "schemaVersion": 1,
            "gameId": "minecraft",
            "packRevision": "mc-demo-v1",
            "session": "synthetic-walk",
            "samples": samples,
        })
        .to_string();

        let knowledge_json = json!({
            "entities": [
                {"entityId": "mc.creeper", "displayName": "Creeper", "kind": "enemy"},
                {"entityId": "mc.pig", "displayName": "Pig", "kind": "passive"}
            ],
            "relationships": [
                {"subjectEntityId": "mc.creeper", "typeId": "effective_against", "objectEntityId": "tool.diamond_sword"}
            ]
        })
        .to_string();

        let patch =
            build_autofill_patch_from_json(&trace_json, Some(&knowledge_json), None, 2).unwrap();
        assert_eq!(patch.game_id, "minecraft");
        assert_eq!(patch.candidates.bindings.len(), 3);
        assert_eq!(patch.candidates.sensors.len(), 2);
        assert_eq!(patch.candidates.sensors[0].fact_id, "hud.prompt_text");
        assert_eq!(patch.candidates.sensors[0].orientation, "");
        assert_eq!(patch.candidates.sensors[1].fact_id, "vital.health_ratio");
        assert_eq!(patch.candidates.sensors[1].orientation, "horizontal");

        // Interact -> Jump occurred in both run-a and run-b!
        assert_eq!(patch.candidates.decks.len(), 1);
        assert_eq!(patch.candidates.decks[0].occurrences, 2);
        assert_eq!(
            patch.candidates.decks[0]
                .entries
                .iter()
                .map(|e| e.leaf_action_id.as_str())
                .collect::<Vec<_>>(),
            vec!["Interact", "Jump"]
        );

        assert_eq!(patch.knowledge.entities.len(), 1);
        assert_eq!(patch.knowledge.entities[0].entity_id, "mc.creeper");
        assert_eq!(
            patch.knowledge.entities[0].relationships[0].object_entity_id,
            "tool.diamond_sword"
        );
        assert_eq!(patch.knowledge.unbound.len(), 1);
        assert_eq!(patch.knowledge.unbound[0].reason, "unknown-entity");

        // Strictly Candidate-only and deterministic; stages cleanly into VirtualPatchSet.
        let blob = serde_json::to_string(&patch).unwrap();
        assert!(!blob.contains("\"Verified\""));
        assert!(blob.contains("\"Candidate\""));

        let vset = stage_autofill_as_virtual_patch_set(&patch).unwrap();
        vset.verify_integrity().unwrap();
        assert_eq!(
            vset.hunks[0].file_path,
            "games/minecraft/autofill-candidates.json"
        );
    }

    #[test]
    fn jsonl_session_bridge_and_bad_sensor_rejection() {
        let jsonl = format!(
            "{}\n{}\n",
            hold_forward_samples()[0],
            hold_forward_samples()[1]
        );
        let (trace, meta) = parse_jsonl_demo_session(&jsonl, "w101", "w101-v1", "sess-01").unwrap();
        let patch = build_autofill_patch_from_trace(&trace, &meta, None, 2).unwrap();
        assert_eq!(patch.candidates.bindings.len(), 1);
        assert_eq!(patch.candidates.bindings[0].semantic_action, "MoveForward");

        let bad_trace = json!({
            "schemaVersion": 1,
            "gameId": "minecraft",
            "packRevision": "v1",
            "samples": [{
                "tMs": 1,
                "event": {"type": "keyDown", "token": "W"},
                "observation": {"sensors": [{"factId": "x", "kind": "magic", "roiKey": "hud.x"}]}
            }]
        })
        .to_string();
        assert!(build_autofill_patch_from_json(&bad_trace, None, None, 2).is_err());
    }

    #[test]
    fn trace_repeats_become_candidate_shared_steps() {
        let step = |t: u32, key: &str, intent: &str| {
            format!(
                r#"{{"tMs":{t},"event":{{"type":"keyDown","token":"{key}","intent":"{intent}"}},"observation":{{}}}}"#
            )
        };
        let trace = |intents: &[(&str, &str)]| {
            let samples: Vec<String> = intents
                .iter()
                .enumerate()
                .map(|(i, (k, a))| step(i as u32 + 1, k, a))
                .collect();
            format!(
                r#"{{"schemaVersion":1,"gameId":"minecraft","packRevision":"0.2.0","samples":[{}]}}"#,
                samples.join(",")
            )
        };
        let (jump, mine) = (("SPACE", "Jump"), ("E", "Mine"));
        let patch =
            build_autofill_patch_from_json(&trace(&[jump, mine, jump, mine]), None, None, 2)
                .expect("patch");
        assert_eq!(patch.repeated_sequences.len(), 1);
        assert_eq!(patch.repeated_sequences[0].expansion, ["Jump", "Mine"]);
        assert_eq!(patch.repeated_sequences[0].frequency, 2);
        // Three identical steps hold the pair only once.
        let once = build_autofill_patch_from_json(&trace(&[jump, jump, jump]), None, None, 2)
            .expect("patch");
        assert!(once.repeated_sequences.is_empty());
    }
}
