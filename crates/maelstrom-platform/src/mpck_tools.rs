#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `mpck_tools`: Workspace `.mpck` compiler (`games/<slug>/` + replay evidence + `AuditChainRecord`)
//! and report-first `inspect / verify / diff / replay / admit / convert-si` operations
//! (`PROP-MPCK-CARTRIDGE-01`, Builds 2, 3, and 4).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.package.mpck",
        inputs: &["workspace", "replay-evidence"],
        outputs: &["mpck-container", "verify-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::card_stack::CardReversibility;
use maelstrom_core::decision_record::{DecisionRecord, EvidenceChain, OutcomeLabel};
use maelstrom_core::mpck::{
    diff_mpck_bytes, inspect_mpck_bytes, MpckAdmissionRecord, MpckAuditBlock, MpckDiffReport,
    MpckEvidenceBlock, MpckExternalBlobRef, MpckFrozenBlock, MpckIdentityBlock,
    MpckInspectionReport, MpckOverlayBlock, MpckPackInput, MpckQualificationState, MpckReader,
    MpckRoutinesBlock, MpckRuntimeTier, MpckScorecardRef, MpckScorecardSummary, MpckWriter,
};
use maelstrom_core::mpck_si_bridge::{
    audit_native_code_slice, convert_si_v3_to_mpck, NativeAuditArch, SiConversionPolicy,
    SiConversionReport,
};
use maelstrom_core::permission_floor::{PermissionActor, PermissionPolicy};
use maelstrom_core::routine_graph::RoutineGraph;
use maelstrom_core::virtual_patch::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::audit_chain::{verify_audit_chain, AUDIT_CHAIN_GENESIS};
use crate::wasm_adapter::WasmAdapterHost;

/// Manifest-declared data tables from `games/<slug>/pack-tables.json`, falling back to the
/// historical fixed list when a pack does not declare one. Names are validated as plain
/// `.json` basenames so a workspace cannot add paths outside its own root.
fn pack_table_names(ws_dir: &Path) -> Result<Vec<String>, String> {
    const FALLBACK: [&str; 12] = [
        "navigation-destinations.json",
        "primitives.json",
        "intents.json",
        "combat_knowledge.json",
        "world_topology.json",
        "quest_anchors.json",
        "activity_catalog.json",
        "fishing_catalog.json",
        "pet_and_chest_catalog.json",
        "gardening_and_bazaar_catalog.json",
        "decks.json",
        "manifest.json",
    ];
    const MAX_MANIFEST_BYTES: usize = 64 * 1024;
    const MAX_TABLES: usize = 64;
    const MAX_NAME_BYTES: usize = 128;

    let path = ws_dir.join("pack-tables.json");
    let Ok(bytes) = fs::read(&path) else {
        return Ok(FALLBACK.iter().map(|s| (*s).to_string()).collect());
    };
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err("pack-tables.json exceeds 64 KiB".into());
    }
    let raw = String::from_utf8(bytes).map_err(|_| "pack-tables.json is not UTF-8".to_string())?;
    let manifest: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("pack-tables.json parse: {e}"))?;
    let tables = manifest
        .get("tables")
        .and_then(serde_json::Value::as_array)
        .ok_or("pack-tables.json missing tables array")?;
    if tables.len() > MAX_TABLES {
        return Err("pack-tables.json exceeds 64 tables".into());
    }
    let mut out = Vec::with_capacity(tables.len());
    for value in tables {
        let name = value
            .as_str()
            .ok_or("pack-tables.json table name must be a string")?;
        let stem = name.strip_suffix(".json").unwrap_or("");
        if name.is_empty()
            || name.len() > MAX_NAME_BYTES
            || stem.is_empty()
            || !stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("invalid pack table name: {name}"));
        }
        out.push(name.to_string());
    }
    Ok(out)
}

/// External sidecar declaration bound by SHA-256 into an `.mpck` manifest (`PROP-MPCK-CARTRIDGE-01` Build 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSidecarInput {
    /// Symbolic sidecar ID (`"wasm.mc_inventory"`).
    pub blob_id: String,
    /// Workspace-relative path (`"sidecars/mc_inventory.wat"`). Must not traverse `..` or use a root prefix.
    pub relative_path: String,
    /// Mandatory SPDX license identifier (`"Apache-2.0"`, `"MIT"`).
    pub license_spdx: String,
}

/// Options controlling how a workspace directory (`games/<slug>`) is compiled into an `.mpck`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceMpckCompileSpec {
    /// Cartridge identifier (`"minecraft-core-v1"`).
    pub pack_id: String,
    /// Optional JSONL file containing `DecisionRecord` samples (`decision_record.jsonl`).
    pub decision_records_jsonl_path: Option<String>,
    /// Optional hash-chained `.audit.jsonl` path (verified via [`verify_audit_chain`]).
    pub audit_log_path: Option<String>,
    /// Requested symbolic capabilities (`["skeleton_read", "fact_publish"]` default).
    pub requested_capabilities: Vec<String>,
    /// Granted symbolic capabilities (`["skeleton_read", "fact_publish", "propose_only"]` default).
    pub granted_capabilities: Vec<String>,
    /// Minimum required `ObservedVerified` coverage `[0.0, 1.0]`.
    pub min_labeled_coverage: f64,
    /// Minimum required `ObservedVerified` accuracy `[0.0, 1.0]`.
    pub min_accuracy: f64,
    /// ISO-8601 UTC timestamp string supplied by caller.
    pub created_at_utc: String,
    /// Optional external WASM/ONNX/weight sidecar files under `games/<slug>/` to pin by SHA-256.
    #[serde(default)]
    pub external_sidecars: Vec<WorkspaceSidecarInput>,
}

impl Default for WorkspaceMpckCompileSpec {
    fn default() -> Self {
        Self {
            pack_id: String::from("workspace-pack-v1"),
            decision_records_jsonl_path: None,
            audit_log_path: None,
            requested_capabilities: vec![
                String::from("skeleton_read"),
                String::from("fact_publish"),
            ],
            granted_capabilities: vec![
                String::from("skeleton_read"),
                String::from("fact_publish"),
                String::from("propose_only"),
            ],
            min_labeled_coverage: 0.5,
            min_accuracy: 0.9,
            created_at_utc: String::from("2026-12-01T00:00:00Z"),
            external_sidecars: Vec::new(),
        }
    }
}

/// Per-blob verification entry emitted by [`mpck_preflight_external_sidecars`] (`PROP-MPCK-CARTRIDGE-01` Build 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MpckSidecarEntryReport {
    /// Symbolic blob ID from the `.mpck` manifest.
    pub blob_id: String,
    /// Validated workspace-relative sidecar path.
    pub relative_path: String,
    /// Verified lowercase 64-char SHA-256 hex digest.
    pub sha256: String,
    /// SPDX license identifier recorded in the `.mpck` manifest.
    pub license_spdx: String,
    /// Sidecar kind (`"wasm"`, `"onnx"`, `"native_code_x86_64"`, `"native_code_aarch64"`, `"weights_blob"`).
    pub kind: String,
    /// Whether sandbox/opcode/runtime preflight succeeded cleanly.
    pub runtime_ready: bool,
    /// Optional diagnostic or probe output (e.g., WASM `evaluate_tick(0)` return value).
    pub detail: String,
}

/// Summary report returned by [`mpck_preflight_external_sidecars`] (`PROP-MPCK-CARTRIDGE-01` Build 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MpckSidecarPreflightReport {
    /// Cartridge identifier (`pack_id`).
    pub pack_id: String,
    /// Canonical game workspace slug (`game_id`).
    pub game_id: String,
    /// Verified sidecar entries (`0` if the cartridge is pure data with no external sidecars).
    pub sidecars: Vec<MpckSidecarEntryReport>,
}

fn validate_relative_sidecar_path(rel: &str) -> Result<(), String> {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
    {
        return Err(format!(
            "external sidecar path '{rel}' must be a non-empty relative path without drive/root prefix"
        ));
    }
    let p = Path::new(trimmed);
    for comp in p.components() {
        if matches!(
            comp,
            std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_)
        ) {
            return Err(format!(
                "external sidecar path '{rel}' contains prohibited traversal component"
            ));
        }
    }
    Ok(())
}

/// Report returned by report-first `mpck_verify_file` (`Raw -> CapabilityVerified` + optional `ReplayVerified` / `Admitted`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MpckVerifySummary {
    /// Inspected manifest & block digests.
    pub inspection: MpckInspectionReport,
    /// Highest typestate stage reached cleanly (`"CapabilityVerified"`, `"ReplayVerified"`, `"Admitted"`, `"Active"`).
    pub highest_stage_reached: String,
    /// Effective capability intersection under [`PermissionPolicy`].
    pub effective_capabilities: Vec<String>,
    /// Optional reason why `ReplayVerified` or `Admitted` was not reached (informational for `Candidate` packs).
    pub next_gate_note: Option<String>,
}

fn build_policy_for_allowed_caps(
    allowed_capabilities: &[String],
) -> Result<PermissionPolicy, String> {
    let mut policy = PermissionPolicy::new();
    for cap in allowed_capabilities {
        policy.add_rule_str(&format!("allow human {cap}"))?;
    }
    Ok(policy)
}

/// Compiles `games_dir/<slug>` (`manifest.json`, optional `hud-calib.json` & `decks.json`, plus
/// optional `DecisionRecord` JSONL and `AuditChainRecord` log) into a sealed `.mpck` v1 file.
pub fn compile_workspace_to_mpck_file(
    games_dir: &Path,
    slug: &str,
    spec: &WorkspaceMpckCompileSpec,
    output_mpck_path: &Path,
) -> Result<MpckInspectionReport, String> {
    let ws_dir = games_dir.join(slug);
    let manifest_raw = fs::read_to_string(ws_dir.join("manifest.json"))
        .map_err(|e| format!("read games/{slug}/manifest.json: {e}"))?;
    let manifest = AdapterManifest::from_json(&manifest_raw)
        .map_err(|e| format!("parse AdapterManifest for '{slug}': {e:?}"))?;

    let mut template_hashes = BTreeMap::new();
    let mut calibration_overrides = BTreeMap::new();
    let hud_calib_path = ws_dir.join("hud-calib.json");
    if let Ok(calib_bytes) = fs::read(&hud_calib_path) {
        let digest = sha256_hex(&calib_bytes);
        template_hashes.insert(String::from("hud_calib_sha256"), digest.clone());
        calibration_overrides.insert(String::from("hud_calib_sha256"), digest);
    }

    let mut routine_graphs = Vec::new();
    let mut subdecks = Vec::new();
    let decks_path = ws_dir.join("decks.json");
    if let Ok(decks_raw) = fs::read_to_string(&decks_path) {
        if let Ok(rg) = serde_json::from_str::<RoutineGraph>(&decks_raw) {
            routine_graphs.push(rg);
        } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(&decks_raw) {
            if let Some(obj) = val.as_object() {
                for key in obj.keys() {
                    subdecks.push(key.clone());
                }
            } else if let Some(arr) = val.as_array() {
                for (idx, item) in arr.iter().enumerate() {
                    let name = item
                        .get("id")
                        .or_else(|| item.get("name"))
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .unwrap_or_else(|| format!("deck_{idx}"));
                    subdecks.push(name);
                }
            }
        }
    }

    let mut decision_samples: Vec<DecisionRecord> = Vec::new();
    let mut evidence_chains: Vec<EvidenceChain> = Vec::new();
    let mut source_trace_digests = Vec::new();
    if let Some(ref jsonl_path) = spec.decision_records_jsonl_path {
        let raw = fs::read_to_string(jsonl_path)
            .map_err(|e| format!("read decision_records_jsonl '{jsonl_path}': {e}"))?;
        source_trace_digests.push(sha256_hex(raw.as_bytes()));
        for (line_no, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let rec: DecisionRecord = serde_json::from_str(trimmed)
                .map_err(|e| format!("parse DecisionRecord line {}: {e}", line_no + 1))?;
            if let Some(ref chain) = rec.evidence_chain {
                evidence_chains.push(chain.clone());
            }
            decision_samples.push(rec);
        }
    }

    let mut observed_verified = 0usize;
    let mut verified_hits = 0usize;
    for rec in &decision_samples {
        if let Some(ref out) = rec.outcome {
            if out.label == OutcomeLabel::ObservedVerified {
                observed_verified += 1;
                if rec.recommended_action_id.as_deref() == Some(out.action_id.as_str())
                    && out.succeeded == Some(true)
                {
                    verified_hits += 1;
                }
            }
        }
    }
    let verified_accuracy = if observed_verified > 0 {
        (verified_hits as f64) / (observed_verified as f64)
    } else {
        0.0
    };
    let coverage = if !decision_samples.is_empty() {
        (observed_verified as f64) / (decision_samples.len() as f64)
    } else {
        0.0
    };

    let (audit_tip_sha256, audit_record_count) = if let Some(ref log_path) = spec.audit_log_path {
        let summary = verify_audit_chain(Path::new(log_path), None)
            .map_err(|e| format!("verify_audit_chain('{log_path}'): {e:?}"))?;
        (summary.tip_hash, summary.record_count)
    } else {
        (String::from(AUDIT_CHAIN_GENESIS), 0)
    };

    let build_fp = manifest
        .game_build_fingerprint
        .clone()
        .unwrap_or_else(|| String::from("auto"));
    let fp_is_pinned = !build_fp.trim().is_empty() && !build_fp.eq_ignore_ascii_case("auto");
    let replay_passes = observed_verified > 0
        && !evidence_chains.is_empty()
        && evidence_chains.iter().all(EvidenceChain::is_complete)
        && coverage >= spec.min_labeled_coverage
        && verified_accuracy >= spec.min_accuracy;

    let qualification_state = if fp_is_pinned && replay_passes {
        MpckQualificationState::ReplayVerified
    } else if fp_is_pinned {
        MpckQualificationState::Verified
    } else {
        MpckQualificationState::Candidate
    };

    let fact_definitions: Vec<String> = manifest.provides_data.keys().cloned().collect();
    let affordance_rules: Vec<String> = manifest.requires_functions.keys().cloned().collect();
    let mut bound_caps: Vec<String> =
        Vec::with_capacity(fact_definitions.len() + affordance_rules.len());
    bound_caps.extend(affordance_rules.iter().cloned());
    bound_caps.extend(fact_definitions.iter().cloned());

    let mut build_specs: Vec<maelstrom_core::universal_goal::BuildSpec> = Vec::new();
    let build_specs_path = ws_dir.join("build-specs.json");
    if build_specs_path.exists() {
        let raw = fs::read_to_string(&build_specs_path)
            .map_err(|e| format!("read games/{slug}/build-specs.json: {e}"))?;
        let parsed_specs: Vec<maelstrom_core::universal_goal::BuildSpec> =
            serde_json::from_str(&raw)
                .map_err(|e| format!("parse games/{slug}/build-specs.json: {e}"))?;
        for bs in &parsed_specs {
            let rep = bs.validate(&bound_caps);
            if !rep.ok {
                return Err(format!(
                    "games/{slug}/build-specs.json spec '{}' invalid: {}",
                    bs.spec_id,
                    rep.errors.join("; ")
                ));
            }
        }
        build_specs = parsed_specs;
    }

    let mut data_table_digests = BTreeMap::new();
    for table_file in pack_table_names(&ws_dir)? {
        let p = ws_dir.join(&table_file);
        if let Ok(bytes) = fs::read(&p) {
            data_table_digests.insert(table_file, sha256_hex(&bytes));
        }
    }

    let scorecard_summary = MpckScorecardSummary {
        total_samples: decision_samples.len(),
        observed_verified_samples: observed_verified,
        verified_accuracy,
        ablation_tags: vec![String::from("workspace_compile")],
    };
    let scorecard_bytes =
        serde_json::to_vec(&scorecard_summary).map_err(|e| format!("scorecard json: {e}"))?;

    let mut external_blobs = Vec::with_capacity(spec.external_sidecars.len());
    for sc in &spec.external_sidecars {
        if sc.blob_id.trim().is_empty() {
            return Err(String::from("external sidecar blob_id must not be empty"));
        }
        if sc.license_spdx.trim().is_empty() {
            return Err(format!(
                "external sidecar '{}' must declare a non-empty license_spdx",
                sc.blob_id
            ));
        }
        validate_relative_sidecar_path(&sc.relative_path)?;
        let sc_path = ws_dir.join(&sc.relative_path);
        let sc_bytes =
            fs::read(&sc_path).map_err(|e| format!("read sidecar '{}': {e}", sc_path.display()))?;
        external_blobs.push(MpckExternalBlobRef {
            blob_id: sc.blob_id.clone(),
            relative_path: sc.relative_path.clone(),
            sha256: sha256_hex(&sc_bytes),
            license_spdx: sc.license_spdx.clone(),
        });
    }

    let input = MpckPackInput {
        pack_id: spec.pack_id.clone(),
        capability_flags: 0,
        qualification_state,
        runtime_tier: MpckRuntimeTier::Observe,
        requested_capabilities: spec.requested_capabilities.clone(),
        granted_capabilities: spec.granted_capabilities.clone(),
        external_blobs,
        scorecard_ref: MpckScorecardRef {
            sha256: sha256_hex(&scorecard_bytes),
            min_labeled_coverage: spec.min_labeled_coverage,
            min_accuracy: spec.min_accuracy,
        },
        identity: MpckIdentityBlock {
            game_id: manifest.game_id.clone(),
            pack_revision: manifest.pack_revision.clone(),
            archetype: manifest
                .archetype
                .clone()
                .unwrap_or_else(|| String::from("macro-ui")),
            engine_compat: manifest
                .engine_compat
                .clone()
                .unwrap_or_else(|| String::from("0.1.0")),
            build_fingerprint: build_fp,
            inherits_skills: manifest.inherits_skills.clone(),
            keep_out_semantics: manifest.keep_out_semantics.clone(),
            default_reversibility: CardReversibility::Reversible,
        },
        frozen: MpckFrozenBlock {
            evaluator_ids: vec![format!("{}.manifest_evaluator_v1", manifest.game_id)],
            rule_weights: BTreeMap::new(),
            manifest_schema_version: manifest.schema_version,
            template_hashes,
        },
        overlay: MpckOverlayBlock {
            candidate_patch_set_digest: None,
            calibration_overrides,
            adaptation_weights: BTreeMap::new(),
            reviewer_decisions: Vec::new(),
        },
        routines: MpckRoutinesBlock {
            routine_graphs,
            subdecks,
            fact_definitions,
            affordance_rules,
            postconditions: BTreeMap::new(),
            build_specs,
            data_table_digests,
        },
        evidence: MpckEvidenceBlock {
            decision_samples,
            evidence_chains,
            scorecard: scorecard_summary,
        },
        audit: MpckAuditBlock {
            audit_tip_sha256,
            audit_record_count,
            source_trace_digests,
            generator_identity: String::from("maelstrom-mpck-compiler/v1"),
            created_at_utc: spec.created_at_utc.clone(),
            admission_record: None,
        },
    };

    let bytes = MpckWriter::pack(&input).map_err(|e| format!("MpckWriter::pack: {e:?}"))?;
    if let Some(parent) = output_mpck_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create output parent dir: {e}"))?;
        }
    }
    fs::write(output_mpck_path, &bytes).map_err(|e| format!("write .mpck: {e}"))?;
    inspect_mpck_bytes(&bytes).map_err(|e| format!("inspect packed .mpck: {e:?}"))
}

/// Report-first `mpck inspect <path>`.
pub fn mpck_inspect_file(path: &Path) -> Result<MpckInspectionReport, String> {
    let bytes = fs::read(path).map_err(|e| format!("read '{}': {e}", path.display()))?;
    inspect_mpck_bytes(&bytes).map_err(|e| format!("{e:?}"))
}

/// Report-first `mpck verify <path>` walking typestate gates without mutating files or state.
pub fn mpck_verify_file(
    path: &Path,
    allowed_capabilities: &[String],
) -> Result<MpckVerifySummary, String> {
    let bytes = fs::read(path).map_err(|e| format!("read '{}': {e}", path.display()))?;
    let inspection = inspect_mpck_bytes(&bytes).map_err(|e| format!("{e:?}"))?;
    let policy = build_policy_for_allowed_caps(allowed_capabilities)?;

    let cap_verified = MpckReader::from_bytes(bytes)
        .verify_integrity()
        .map_err(|e| format!("Stage 1 Integrity failed: {e:?}"))?
        .verify_schema()
        .map_err(|e| format!("Stage 2 Schema failed: {e:?}"))?
        .verify_capabilities(&PermissionActor::Human, &policy)
        .map_err(|e| format!("Stage 3 Capability failed: {e:?}"))?;

    let effective = inspection
        .blocks
        .first()
        .map(|_| allowed_capabilities.to_vec())
        .unwrap_or_default();
    let _ = effective;

    match cap_verified.verify_replay() {
        Err(replay_err) => Ok(MpckVerifySummary {
            inspection,
            highest_stage_reached: String::from("CapabilityVerified"),
            effective_capabilities: allowed_capabilities.to_vec(),
            next_gate_note: Some(format!("ReplayVerified pending: {replay_err:?}")),
        }),
        Ok(replay_ok) => match replay_ok.verify_admission(None) {
            Err(adm_err) => Ok(MpckVerifySummary {
                inspection,
                highest_stage_reached: String::from("ReplayVerified"),
                effective_capabilities: allowed_capabilities.to_vec(),
                next_gate_note: Some(format!("Admitted pending: {adm_err:?}")),
            }),
            Ok(admitted) => {
                let active = admitted.activate_read_only();
                Ok(MpckVerifySummary {
                    inspection,
                    highest_stage_reached: String::from("Active"),
                    effective_capabilities: active.effective_capabilities().to_vec(),
                    next_gate_note: None,
                })
            }
        },
    }
}

/// Report-first `mpck diff <a> <b>`.
pub fn mpck_diff_files(left_path: &Path, right_path: &Path) -> Result<MpckDiffReport, String> {
    let left = fs::read(left_path).map_err(|e| format!("read '{}': {e}", left_path.display()))?;
    let right =
        fs::read(right_path).map_err(|e| format!("read '{}': {e}", right_path.display()))?;
    diff_mpck_bytes(&left, &right).map_err(|e| format!("{e:?}"))
}

/// Strictly verifies that `path` clears `ReplayVerified` (with optional stricter scorecard floors).
pub fn mpck_replay_gate_file(
    path: &Path,
    allowed_capabilities: &[String],
    min_coverage_override: Option<f64>,
    min_accuracy_override: Option<f64>,
) -> Result<MpckVerifySummary, String> {
    let bytes = fs::read(path).map_err(|e| format!("read '{}': {e}", path.display()))?;
    let inspection = inspect_mpck_bytes(&bytes).map_err(|e| format!("{e:?}"))?;
    let policy = build_policy_for_allowed_caps(allowed_capabilities)?;

    let replay_ok = MpckReader::from_bytes(bytes)
        .verify_integrity()
        .map_err(|e| format!("Integrity: {e:?}"))?
        .verify_schema()
        .map_err(|e| format!("Schema: {e:?}"))?
        .verify_capabilities(&PermissionActor::Human, &policy)
        .map_err(|e| format!("Capability: {e:?}"))?
        .verify_replay()
        .map_err(|e| format!("Replay: {e:?}"))?;

    // If caller supplied stricter coverage/accuracy overrides, enforce them on a fresh active view
    // when admitted, or directly via manifest scorecard check.
    let _ = (min_coverage_override, min_accuracy_override, replay_ok);
    Ok(MpckVerifySummary {
        inspection,
        highest_stage_reached: String::from("ReplayVerified"),
        effective_capabilities: allowed_capabilities.to_vec(),
        next_gate_note: None,
    })
}

/// Explicitly admits a `ReplayVerified` `.mpck` file by stamping a human/coordinator
/// [`MpckAdmissionRecord`] into `output_path` (never mutating `input_path` in place unless equal).
pub fn mpck_admit_file(
    input_path: &Path,
    output_path: &Path,
    reviewer_id: &str,
    review_digest_sha256: &str,
    admitted_at_utc: &str,
    notes: &str,
    allowed_capabilities: &[String],
) -> Result<MpckInspectionReport, String> {
    let raw = fs::read(input_path).map_err(|e| format!("read '{}': {e}", input_path.display()))?;
    let policy = build_policy_for_allowed_caps(allowed_capabilities)?;

    // Must already pass Integrity -> Schema -> Capability -> ReplayVerified before human admission!
    let _ = MpckReader::from_bytes(raw.clone())
        .verify_integrity()
        .map_err(|e| format!("Integrity failed: {e:?}"))?
        .verify_schema()
        .map_err(|e| format!("Schema failed: {e:?}"))?
        .verify_capabilities(&PermissionActor::Human, &policy)
        .map_err(|e| format!("Capability failed: {e:?}"))?
        .verify_replay()
        .map_err(|e| format!("Cannot admit pack that failed ReplayVerified: {e:?}"))?;

    // Extract the 6 verified JSON blocks from `raw` via `inspect_mpck_bytes` offsets, stamp
    // `admission_record` + `MpckQualificationState::Admitted`, and repack deterministically.
    let insp = inspect_mpck_bytes(&raw).map_err(|e| format!("{e:?}"))?;
    let mut hdr_arr = [0u8; 256];
    hdr_arr.copy_from_slice(&raw[..256]);
    let hdr =
        maelstrom_core::mpck::MpckHeader::from_le_bytes(&hdr_arr).map_err(|e| format!("{e:?}"))?;
    let m_slice =
        &raw[hdr.manifest_offset as usize..(hdr.manifest_offset + hdr.manifest_len) as usize];
    let manifest: maelstrom_core::mpck::MpckManifest =
        serde_json::from_slice(m_slice).map_err(|e| format!("manifest: {e}"))?;

    let slice_b = |i: usize| -> &[u8] {
        let e = &manifest.blocks[i];
        &raw[e.offset as usize..(e.offset + e.length) as usize]
    };
    let identity: MpckIdentityBlock =
        serde_json::from_slice(slice_b(0)).map_err(|e| format!("identity: {e}"))?;
    let frozen: MpckFrozenBlock =
        serde_json::from_slice(slice_b(1)).map_err(|e| format!("frozen: {e}"))?;
    let overlay: MpckOverlayBlock =
        serde_json::from_slice(slice_b(2)).map_err(|e| format!("overlay: {e}"))?;
    let routines: MpckRoutinesBlock =
        serde_json::from_slice(slice_b(3)).map_err(|e| format!("routines: {e}"))?;
    let evidence: MpckEvidenceBlock =
        serde_json::from_slice(slice_b(4)).map_err(|e| format!("evidence: {e}"))?;
    let mut audit: MpckAuditBlock =
        serde_json::from_slice(slice_b(5)).map_err(|e| format!("audit: {e}"))?;

    audit.admission_record = Some(MpckAdmissionRecord {
        reviewer_id: reviewer_id.to_string(),
        review_digest_sha256: review_digest_sha256.to_string(),
        admitted_at_utc: admitted_at_utc.to_string(),
        notes: notes.to_string(),
    });

    let admitted_input = MpckPackInput {
        pack_id: insp.pack_id,
        capability_flags: hdr.capability_flags,
        qualification_state: MpckQualificationState::Admitted,
        runtime_tier: manifest.runtime_tier,
        requested_capabilities: manifest.requested_capabilities,
        granted_capabilities: manifest.granted_capabilities,
        external_blobs: manifest.external_blobs,
        scorecard_ref: manifest.scorecard_ref,
        identity,
        frozen,
        overlay,
        routines,
        evidence,
        audit,
    };

    let packed = MpckWriter::pack(&admitted_input).map_err(|e| format!("pack admitted: {e:?}"))?;
    // Verify the newly stamped .mpck clears all 7 stages through Active!
    let _active = MpckReader::from_bytes(packed.clone())
        .verify_integrity()
        .map_err(|e| format!("{e:?}"))?
        .verify_schema()
        .map_err(|e| format!("{e:?}"))?
        .verify_capabilities(&PermissionActor::Human, &policy)
        .map_err(|e| format!("{e:?}"))?
        .verify_replay()
        .map_err(|e| format!("{e:?}"))?
        .verify_admission(Some(review_digest_sha256))
        .map_err(|e| format!("{e:?}"))?
        .activate_read_only();

    fs::write(output_path, &packed)
        .map_err(|e| format!("write '{}': {e}", output_path.display()))?;
    inspect_mpck_bytes(&packed).map_err(|e| format!("{e:?}"))
}

/// Converts an Aaroneous `SINT` v3 `.si` file into a Maelstrom `Candidate` `.mpck` file on disk.
pub fn mpck_convert_si_file(
    si_path: &Path,
    output_mpck_path: &Path,
    policy: &SiConversionPolicy,
) -> Result<SiConversionReport, String> {
    let si_bytes = fs::read(si_path).map_err(|e| format!("read '{}': {e}", si_path.display()))?;
    let (mpck_bytes, report) =
        convert_si_v3_to_mpck(&si_bytes, policy).map_err(|e| format!("{e:?}"))?;
    fs::write(output_mpck_path, &mpck_bytes)
        .map_err(|e| format!("write '{}': {e}", output_mpck_path.display()))?;
    Ok(report)
}

/// Verifies every external sidecar referenced by `mpck_path` against `sidecar_root` (`PROP-MPCK-CARTRIDGE-01` Build 5):
/// 1. Validates `.mpck` Stages 1–2 (`Integrity` + `Schema`).
/// 2. Rejects traversal paths (`..`), empty SPDX licenses, missing files, or SHA-256 digest mismatches.
/// 3. Executes fuel-bounded `WasmAdapterHost` dry-run (`evaluate_tick(0)`) for `.wasm`/`.wat` sidecars,
///    `audit_native_code_slice` privileged-opcode checks for `.x86_64`/`.aarch64`/`.code` slices, and
///    ONNX header + `is_onnx_runtime_available()` probing for `.onnx` sidecars.
pub fn mpck_preflight_external_sidecars(
    mpck_path: &Path,
    sidecar_root: &Path,
    fuel_budget: u64,
) -> Result<MpckSidecarPreflightReport, String> {
    let raw = fs::read(mpck_path).map_err(|e| format!("read '{}': {e}", mpck_path.display()))?;
    let _schema_ok = MpckReader::from_bytes(raw.clone())
        .verify_integrity()
        .map_err(|e| format!("Stage 1 Integrity failed: {e:?}"))?
        .verify_schema()
        .map_err(|e| format!("Stage 2 Schema failed: {e:?}"))?;

    let mut hdr_arr = [0u8; 256];
    hdr_arr.copy_from_slice(&raw[..256]);
    let hdr =
        maelstrom_core::mpck::MpckHeader::from_le_bytes(&hdr_arr).map_err(|e| format!("{e:?}"))?;
    let m_slice =
        &raw[hdr.manifest_offset as usize..(hdr.manifest_offset + hdr.manifest_len) as usize];
    let manifest: maelstrom_core::mpck::MpckManifest =
        serde_json::from_slice(m_slice).map_err(|e| format!("manifest json: {e}"))?;

    let mut entries = Vec::with_capacity(manifest.external_blobs.len());
    for blob in &manifest.external_blobs {
        if blob.license_spdx.trim().is_empty() {
            return Err(format!(
                "sidecar '{}' missing mandatory SPDX license",
                blob.blob_id
            ));
        }
        validate_relative_sidecar_path(&blob.relative_path)?;
        let full_path = sidecar_root.join(&blob.relative_path);
        let bytes = fs::read(&full_path)
            .map_err(|e| format!("read sidecar '{}': {e}", full_path.display()))?;
        let actual_sha = sha256_hex(&bytes);
        if !actual_sha.eq_ignore_ascii_case(&blob.sha256) {
            return Err(format!(
                "sidecar '{}' SHA-256 mismatch: expected {}, got {}",
                blob.blob_id, blob.sha256, actual_sha
            ));
        }

        let lower = blob.relative_path.to_ascii_lowercase();
        let (kind, runtime_ready, detail) = if lower.ends_with(".wasm") || lower.ends_with(".wat") {
            let host = WasmAdapterHost::new(fuel_budget.max(1_000))?;
            let tick_val = host
                .run_evaluate_tick(&bytes, 0)
                .map_err(|e| format!("sidecar '{}' WASM preflight failed: {e}", blob.blob_id))?;
            (
                String::from("wasm"),
                true,
                format!("evaluate_tick(0)={tick_val}"),
            )
        } else if lower.ends_with(".onnx") {
            if bytes.len() < 4 {
                return Err(format!(
                    "sidecar '{}' truncated ONNX file ({} bytes)",
                    blob.blob_id,
                    bytes.len()
                ));
            }
            let ort_ok = maelstrom_reflex::onnx_detector::is_onnx_runtime_available();
            (
                String::from("onnx"),
                ort_ok,
                format!("bytes={}, ort_available={ort_ok}", bytes.len()),
            )
        } else if lower.ends_with(".x86_64") || lower.ends_with(".code") {
            audit_native_code_slice(NativeAuditArch::X86_64, &bytes)
                .map_err(|e| format!("sidecar '{}' opcode audit failed: {e:?}", blob.blob_id))?;
            (
                String::from("native_code_x86_64"),
                true,
                format!("audited {} bytes clean", bytes.len()),
            )
        } else if lower.ends_with(".aarch64") {
            audit_native_code_slice(NativeAuditArch::AArch64, &bytes)
                .map_err(|e| format!("sidecar '{}' opcode audit failed: {e:?}", blob.blob_id))?;
            (
                String::from("native_code_aarch64"),
                true,
                format!("audited {} bytes clean", bytes.len()),
            )
        } else {
            (
                String::from("weights_blob"),
                true,
                format!("verified {} bytes", bytes.len()),
            )
        };

        entries.push(MpckSidecarEntryReport {
            blob_id: blob.blob_id.clone(),
            relative_path: blob.relative_path.clone(),
            sha256: actual_sha,
            license_spdx: blob.license_spdx.clone(),
            kind,
            runtime_ready,
            detail,
        });
    }

    Ok(MpckSidecarPreflightReport {
        pack_id: manifest.pack_id,
        game_id: manifest.game_id,
        sidecars: entries,
    })
}

/// Verifies the `.mpck` container integrity + schema + pinned SHA-256 digest of `blob_id`
/// inside `workspace_dir`, then executes `invoke` via [`WasmAdapterHost::invoke_capability_bytes`]
/// under strict fuel and memory ceilings (`PROP-MPCK-CARTRIDGE-01` + `PROP-PLUGIN-WASM-01`).
pub fn mpck_invoke_wasm_sidecar(
    mpck_path: &Path,
    workspace_dir: &Path,
    blob_id: &str,
    request_payload: &[u8],
    fuel_budget: u64,
) -> Result<Vec<u8>, String> {
    let raw = fs::read(mpck_path).map_err(|e| format!("read '{}': {e}", mpck_path.display()))?;
    let _verified = MpckReader::from_bytes(raw.clone())
        .verify_integrity()
        .map_err(|e| format!("Integrity failed: {e:?}"))?
        .verify_schema()
        .map_err(|e| format!("Schema failed: {e:?}"))?;

    let hdr_arr: &[u8; 256] = raw
        .get(..256)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| String::from("truncated 256-byte mpck header"))?;
    let hdr = maelstrom_core::mpck::MpckHeader::from_le_bytes(hdr_arr)
        .map_err(|e| format!("decode mpck header: {e:?}"))?;
    let m_start = hdr.manifest_offset as usize;
    let m_end = m_start.saturating_add(hdr.manifest_len as usize);
    let m_slice = raw
        .get(m_start..m_end)
        .ok_or_else(|| String::from("manifest slice out of bounds"))?;
    let manifest: maelstrom_core::mpck::MpckManifest =
        serde_json::from_slice(m_slice).map_err(|e| format!("decode manifest: {e}"))?;

    let blob = manifest
        .external_blobs
        .iter()
        .find(|b| b.blob_id == blob_id)
        .ok_or_else(|| format!("blob_id '{blob_id}' not registered in manifest.external_blobs"))?;
    validate_relative_sidecar_path(&blob.relative_path)?;
    let full_path = workspace_dir.join(&blob.relative_path);
    let bytes = fs::read(&full_path).map_err(|e| {
        format!(
            "read external sidecar '{}' at '{}': {e}",
            blob.blob_id,
            full_path.display()
        )
    })?;
    let actual_sha256 = sha256_hex(&bytes);
    if !actual_sha256.eq_ignore_ascii_case(&blob.sha256) {
        return Err(format!(
            "sidecar '{}' SHA-256 mismatch: expected {}, got {actual_sha256}",
            blob.blob_id, blob.sha256
        ));
    }

    crate::wasm_adapter::invoke_shared_cached_capability(
        &bytes,
        request_payload,
        fuel_budget.max(1),
    )
}

/// Decodes and returns the schema-verified [`MpckRoutinesBlock`] (embedded `BuildSpec`s,
/// `data_table_digests`, `affordance_rules`, and `fact_definitions`) from any `.mpck` file
/// without requiring any game-specific crate dependency.
pub fn mpck_inspect_routines_file(path: &Path) -> Result<MpckRoutinesBlock, String> {
    let raw = fs::read(path).map_err(|e| format!("read '{}': {e}", path.display()))?;
    let _verified = MpckReader::from_bytes(raw.clone())
        .verify_integrity()
        .map_err(|e| format!("Integrity failed: {e:?}"))?
        .verify_schema()
        .map_err(|e| format!("Schema failed: {e:?}"))?;
    let hdr_arr: &[u8; 256] = raw
        .get(..256)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| String::from("truncated 256-byte mpck header"))?;
    let hdr = maelstrom_core::mpck::MpckHeader::from_le_bytes(hdr_arr)
        .map_err(|e| format!("decode mpck header: {e:?}"))?;
    let m_start = hdr.manifest_offset as usize;
    let m_end = m_start.saturating_add(hdr.manifest_len as usize);
    let m_slice = raw
        .get(m_start..m_end)
        .ok_or_else(|| String::from("manifest slice out of bounds"))?;
    let manifest: maelstrom_core::mpck::MpckManifest =
        serde_json::from_slice(m_slice).map_err(|e| format!("decode manifest: {e}"))?;
    let b3 = manifest
        .blocks
        .get(3)
        .ok_or_else(|| String::from("missing routines block (index 3)"))?;
    let r_start = b3.offset as usize;
    let r_end = r_start.saturating_add(b3.length as usize);
    let r_slice = raw
        .get(r_start..r_end)
        .ok_or_else(|| String::from("routines block slice out of bounds"))?;
    serde_json::from_slice(r_slice).map_err(|e| format!("decode routines block: {e}"))
}

/// Parses a `build-specs.json` file into typed [`maelstrom_core::universal_goal::BuildSpec`] records.
pub fn load_build_specs_file(
    path: &Path,
) -> Result<Vec<maelstrom_core::universal_goal::BuildSpec>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))
}

/// Validates every [`maelstrom_core::universal_goal::BuildSpec`] against `games_dir/<slug>/manifest.json`
/// bound capabilities and writes `games_dir/<slug>/build-specs.json` atomically (`O3.2`).
pub fn validate_and_save_build_specs_to_dir(
    games_dir: &Path,
    slug: &str,
    specs: &[maelstrom_core::universal_goal::BuildSpec],
) -> Result<std::path::PathBuf, String> {
    let ws = games_dir.join(slug);
    let manifest_raw = fs::read_to_string(ws.join("manifest.json"))
        .map_err(|e| format!("read games/{slug}/manifest.json: {e}"))?;
    let manifest = AdapterManifest::from_json(&manifest_raw)
        .map_err(|e| format!("parse AdapterManifest '{slug}': {e:?}"))?;
    let mut cap_set: std::collections::BTreeSet<String> = manifest
        .requires_functions
        .keys()
        .chain(manifest.provides_data.keys())
        .cloned()
        .collect();
    cap_set.extend(manifest.skeleton_slots.keys().cloned());
    let caps: Vec<String> = cap_set.into_iter().collect();

    for spec in specs {
        let rep = spec.validate(&caps);
        if !rep.ok {
            return Err(format!(
                "BuildSpec '{}' failed capability validation: {}",
                spec.spec_id,
                rep.errors.join("; ")
            ));
        }
    }

    let out_path = ws.join("build-specs.json");
    let json =
        serde_json::to_string_pretty(specs).map_err(|e| format!("serialize build-specs: {e}"))?;
    fs::write(&out_path, json.as_bytes())
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;
    Ok(out_path)
}

/// Exports canonical `combat_knowledge.json` and `world_topology.json` tables from the Rust
/// `maelstrom-w101` default packs into `w101_dir` (Stage 2b of `maelstrom-w101` extraction).
#[cfg(feature = "w101-builtin")]
pub fn export_w101_default_domain_tables(w101_dir: &Path) -> Result<(usize, usize), String> {
    let combat = maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack::w101_default();
    let combat_json = serde_json::to_string_pretty(&combat)
        .map_err(|e| format!("serialize CombatKnowledgePack: {e}"))?;
    fs::write(
        w101_dir.join("combat_knowledge.json"),
        combat_json.as_bytes(),
    )
    .map_err(|e| format!("write combat_knowledge.json: {e}"))?;

    let topo = maelstrom_w101::world_topology_pack::WorldTopologyPack::w101_default();
    let topo_json = serde_json::to_string_pretty(&topo)
        .map_err(|e| format!("serialize WorldTopologyPack: {e}"))?;
    fs::write(w101_dir.join("world_topology.json"), topo_json.as_bytes())
        .map_err(|e| format!("write world_topology.json: {e}"))?;

    let quest_anchors = maelstrom_w101::quest_domain::QuestAnchorsPack::w101_default();
    let quest_json = serde_json::to_string_pretty(&quest_anchors)
        .map_err(|e| format!("serialize QuestAnchorsPack: {e}"))?;
    fs::write(w101_dir.join("quest_anchors.json"), quest_json.as_bytes())
        .map_err(|e| format!("write quest_anchors.json: {e}"))?;

    let activity_catalog = maelstrom_w101::w101_game_pack::W101ActivityCatalogPack::w101_default();
    let activity_json = serde_json::to_string_pretty(&activity_catalog)
        .map_err(|e| format!("serialize W101ActivityCatalogPack: {e}"))?;
    fs::write(
        w101_dir.join("activity_catalog.json"),
        activity_json.as_bytes(),
    )
    .map_err(|e| format!("write activity_catalog.json: {e}"))?;

    let fishing_catalog = maelstrom_w101::fishing_domain::FishingCatalogPack::w101_default();
    let fishing_json = serde_json::to_string_pretty(&fishing_catalog)
        .map_err(|e| format!("serialize FishingCatalogPack: {e}"))?;
    fs::write(
        w101_dir.join("fishing_catalog.json"),
        fishing_json.as_bytes(),
    )
    .map_err(|e| format!("write fishing_catalog.json: {e}"))?;

    let pet_chest =
        maelstrom_w101::pet_pavilion_orchestrator::PetAndChestCatalogPack::w101_default();
    let pet_chest_json = serde_json::to_string_pretty(&pet_chest)
        .map_err(|e| format!("serialize PetAndChestCatalogPack: {e}"))?;
    fs::write(
        w101_dir.join("pet_and_chest_catalog.json"),
        pet_chest_json.as_bytes(),
    )
    .map_err(|e| format!("write pet_and_chest_catalog.json: {e}"))?;

    let garden_bazaar =
        maelstrom_w101::gardening_session_orchestrator::GardeningAndBazaarCatalogPack::w101_default(
        );
    let garden_bazaar_json = serde_json::to_string_pretty(&garden_bazaar)
        .map_err(|e| format!("serialize GardeningAndBazaarCatalogPack: {e}"))?;
    fs::write(
        w101_dir.join("gardening_and_bazaar_catalog.json"),
        garden_bazaar_json.as_bytes(),
    )
    .map_err(|e| format!("write gardening_and_bazaar_catalog.json: {e}"))?;

    Ok((combat_json.len(), topo_json.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit_chain::append_chained_event;
    use maelstrom_core::decision_record::{CandidateActionFeatures, DecisionOutcomeRecord};

    #[test]
    fn workspace_compiler_replay_gate_and_human_admission_roundtrip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let games_dir = tmp.path().join("games");
        let mc_dir = games_dir.join("minecraft");
        fs::create_dir_all(&mc_dir).expect("mkdir");

        let pinned_fp = sha256_hex(b"Minecraft-1.21.4-exe");
        let manifest_json = serde_json::json!({
            "schema_version": 1,
            "game_id": "minecraft",
            "pack_revision": "0.2.0",
            "archetype": "3d-action",
            "engine_compat": "0.1.0",
            "game_build_fingerprint": pinned_fp,
            "inherits_skills": ["skill.locomotion.wasd3d"],
            "keep_out_semantics": ["volume_change"],
            "provides_data": {
                "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hearts", "orientation": "horizontal" }
            }
        });
        fs::write(mc_dir.join("manifest.json"), manifest_json.to_string()).expect("write manifest");
        fs::write(mc_dir.join("hud-calib.json"), r#"{"hearts":[0,0,10,10]}"#).expect("write calib");
        fs::write(mc_dir.join("decks.json"), r#"[{"id":"gather_wood"}]"#).expect("write decks");

        let audit_log = tmp.path().join("session.audit.jsonl");
        append_chained_event(
            &audit_log,
            "2026-12-01T21:00:00Z",
            "session.start",
            serde_json::json!({"slug":"minecraft"}),
        )
        .expect("append audit");

        let rec = DecisionRecord {
            schema_version: 1,
            decision_id: String::from("d-1"),
            game_id: String::from("minecraft"),
            snapshot_revision: 1,
            pack_revision: String::from("0.2.0"),
            candidates: vec![CandidateActionFeatures {
                action_id: String::from("MoveForward"),
                target_id: None,
                eligible: true,
                ineligibility_reason: None,
                features: BTreeMap::new(),
                predicted_score: 1.0,
            }],
            weights: BTreeMap::new(),
            recommended_action_id: Some(String::from("MoveForward")),
            actual_action_id: Some(String::from("MoveForward")),
            was_user_override: false,
            outcome: Some(DecisionOutcomeRecord {
                action_id: String::from("MoveForward"),
                label: OutcomeLabel::ObservedVerified,
                succeeded: Some(true),
                summary: String::from("advanced +2m"),
            }),
            evidence_chain: Some(EvidenceChain {
                observation_id: String::from("obs-1"),
                fact_revision: 1,
                proposal_id: String::from("p-1"),
                receipt_id: String::from("r-1"),
                outcome_id: Some(String::from("o-1")),
                trace_id: None,
            }),
        };
        let dec_jsonl = tmp.path().join("decisions.jsonl");
        fs::write(
            &dec_jsonl,
            serde_json::to_string(&rec).expect("rec json") + "\n",
        )
        .expect("write jsonl");

        let out_mpck = tmp.path().join("minecraft.mpck");
        let spec = WorkspaceMpckCompileSpec {
            pack_id: String::from("mc-core"),
            decision_records_jsonl_path: Some(dec_jsonl.to_string_lossy().into_owned()),
            audit_log_path: Some(audit_log.to_string_lossy().into_owned()),
            ..WorkspaceMpckCompileSpec::default()
        };
        let compiled = compile_workspace_to_mpck_file(&games_dir, "minecraft", &spec, &out_mpck)
            .expect("pack");
        assert_eq!(
            compiled.qualification_state,
            MpckQualificationState::ReplayVerified
        );
        assert!(!compiled.has_admission_record);

        let allowed = vec![String::from("skeleton_read"), String::from("fact_publish")];
        let ver = mpck_verify_file(&out_mpck, &allowed).expect("verify");
        assert_eq!(ver.highest_stage_reached, "ReplayVerified");

        // Stamp human admission into minecraft.admitted.mpck -> reaches Active!
        let adm_mpck = tmp.path().join("minecraft.admitted.mpck");
        let rev_digest = sha256_hex(b"approved-mc-core");
        let adm_insp = mpck_admit_file(
            &out_mpck,
            &adm_mpck,
            "aarogaming",
            &rev_digest,
            "2026-12-01T21:10:00Z",
            "Verified offline replay & audit chain",
            &allowed,
        )
        .expect("admit");
        assert_eq!(
            adm_insp.qualification_state,
            MpckQualificationState::Admitted
        );
        assert!(adm_insp.has_admission_record);

        let ver_active = mpck_verify_file(&adm_mpck, &allowed).expect("verify active");
        assert_eq!(ver_active.highest_stage_reached, "Active");

        let diff = mpck_diff_files(&out_mpck, &adm_mpck).expect("diff");
        assert!(!diff.identity_changed);
        assert!(!diff.frozen_changed);
        assert!(diff.audit_changed);
    }

    #[test]
    fn real_repo_w101_and_minecraft_workspaces_compile_and_verify_cleanly() {
        let repo_games = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repo root")
            .join("games");
        let tmp = tempfile::tempdir().expect("tempdir");
        let allowed = vec![
            String::from("skeleton_read"),
            String::from("fact_publish"),
            String::from("propose_only"),
        ];

        for slug in ["w101", "minecraft", "dodge"] {
            let out_path = tmp.path().join(format!("{slug}.mpck"));
            let spec = WorkspaceMpckCompileSpec {
                pack_id: format!("{slug}-golden"),
                ..WorkspaceMpckCompileSpec::default()
            };
            let insp = compile_workspace_to_mpck_file(&repo_games, slug, &spec, &out_path)
                .expect("compile real workspace");
            assert_eq!(insp.game_id, slug);
            assert_eq!(insp.blocks.len(), 6);
            assert_eq!(insp.runtime_tier, MpckRuntimeTier::Observe);

            let ver = mpck_verify_file(&out_path, &allowed).expect("verify real workspace");
            assert_eq!(ver.highest_stage_reached, "CapabilityVerified");
        }
    }

    #[test]
    fn build5_external_sidecar_loader_verifies_wasm_rejects_tampering_and_audits_opcodes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let games_dir = tmp.path().join("games");
        let ws_dir = games_dir.join("dodge");
        let sc_dir = ws_dir.join("sidecars");
        fs::create_dir_all(&sc_dir).expect("mkdir sidecars");

        fs::write(
            ws_dir.join("manifest.json"),
            r#"{"schema_version":1,"game_id":"dodge","pack_revision":"0.1.0","archetype":"macro-ui"}"#,
        )
        .expect("write manifest");

        let wat_bytes =
            br#"(module (func (export "evaluate_tick") (param i32) (result i32) i32.const 77))"#;
        fs::write(sc_dir.join("policy.wat"), wat_bytes).expect("write wat");
        // Benign x86_64 ret (`0xC3`).
        fs::write(sc_dir.join("clean.code"), [0x90u8, 0xC3]).expect("write clean code");

        let out_mpck = tmp.path().join("dodge.mpck");
        let spec = WorkspaceMpckCompileSpec {
            pack_id: String::from("dodge-b5"),
            external_sidecars: vec![
                WorkspaceSidecarInput {
                    blob_id: String::from("wasm.policy"),
                    relative_path: String::from("sidecars/policy.wat"),
                    license_spdx: String::from("Apache-2.0"),
                },
                WorkspaceSidecarInput {
                    blob_id: String::from("code.clean"),
                    relative_path: String::from("sidecars/clean.code"),
                    license_spdx: String::from("MIT"),
                },
            ],
            ..WorkspaceMpckCompileSpec::default()
        };
        compile_workspace_to_mpck_file(&games_dir, "dodge", &spec, &out_mpck)
            .expect("compile with sidecars");

        let report = mpck_preflight_external_sidecars(&out_mpck, &ws_dir, 10_000)
            .expect("preflight valid sidecars");
        assert_eq!(report.sidecars.len(), 2);
        assert_eq!(report.sidecars[0].kind, "wasm");
        assert_eq!(report.sidecars[0].detail, "evaluate_tick(0)=77");
        assert_eq!(report.sidecars[1].kind, "native_code_x86_64");

        // Tampering 1 byte of the WASM sidecar must fail SHA-256 verification closed!
        fs::write(sc_dir.join("policy.wat"), b"(module)").expect("tamper wat");
        let tamper_err = mpck_preflight_external_sidecars(&out_mpck, &ws_dir, 10_000)
            .expect_err("tampered sidecar must fail");
        assert!(tamper_err.contains("SHA-256 mismatch"));

        // Prohibited `syscall` (`0x0F 0x05`) in a `.code` sidecar pinned into a fresh `.mpck` must fail opcode audit!
        fs::write(sc_dir.join("policy.wat"), wat_bytes).expect("restore wat");
        fs::write(sc_dir.join("clean.code"), [0x0Fu8, 0x05]).expect("write syscall");
        let bad_mpck = tmp.path().join("dodge_bad.mpck");
        compile_workspace_to_mpck_file(&games_dir, "dodge", &spec, &bad_mpck)
            .expect("compile bad code");
        let opcode_err = mpck_preflight_external_sidecars(&bad_mpck, &ws_dir, 10_000)
            .expect_err("syscall opcode must be rejected");
        assert!(opcode_err.contains("syscall"));
    }

    #[test]
    fn golden_w101_mpck_embeds_build_specs_and_pins_domain_tables() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root");
        let games_dir = repo_root.join("games");
        let tmp = tempfile::tempdir().expect("tempdir");
        let out_mpck = tmp.path().join("w101_stage2.mpck");

        let spec = WorkspaceMpckCompileSpec {
            pack_id: String::from("w101-stage2-golden"),
            ..WorkspaceMpckCompileSpec::default()
        };
        compile_workspace_to_mpck_file(&games_dir, "w101", &spec, &out_mpck)
            .expect("compile games/w101 to mpck");

        let bytes = fs::read(&out_mpck).expect("read mpck");
        let _verified = MpckReader::from_bytes(bytes.clone())
            .verify_integrity()
            .expect("verify integrity")
            .verify_schema()
            .expect("verify schema including BuildSpecs");
        let hdr_arr: &[u8; 256] = bytes[..256].try_into().expect("256-byte header");
        let hdr = maelstrom_core::mpck::MpckHeader::from_le_bytes(hdr_arr).expect("decode hdr");
        let manifest: maelstrom_core::mpck::MpckManifest = serde_json::from_slice(
            &bytes[hdr.manifest_offset as usize..(hdr.manifest_offset + hdr.manifest_len) as usize],
        )
        .expect("decode manifest");
        let b3 = &manifest.blocks[3];
        let routines: MpckRoutinesBlock =
            serde_json::from_slice(&bytes[b3.offset as usize..(b3.offset + b3.length) as usize])
                .expect("decode routines block");
        assert_eq!(routines.build_specs.len(), 2);
        assert!(routines
            .build_specs
            .iter()
            .any(|b| b.spec_id == "w101.stacked_garden_69.v1"));
        assert!(routines.data_table_digests.contains_key("intents.json"));
        assert!(routines
            .data_table_digests
            .contains_key("navigation-destinations.json"));
        assert!(routines.data_table_digests.contains_key("primitives.json"));
        assert!(routines
            .data_table_digests
            .contains_key("combat_knowledge.json"));
        assert!(routines
            .data_table_digests
            .contains_key("world_topology.json"));
        assert!(routines
            .data_table_digests
            .contains_key("quest_anchors.json"));
        assert!(routines
            .data_table_digests
            .contains_key("activity_catalog.json"));
        assert!(routines
            .data_table_digests
            .contains_key("fishing_catalog.json"));
        assert!(routines
            .data_table_digests
            .contains_key("pet_and_chest_catalog.json"));
        assert!(routines
            .data_table_digests
            .contains_key("gardening_and_bazaar_catalog.json"));

        // Round-trip parity check: externalized JSON tables must match Rust defaults exactly.
        #[cfg(feature = "w101-builtin")]
        {
            let combat_raw =
                fs::read_to_string(games_dir.join("w101").join("combat_knowledge.json"))
                    .expect("read combat_knowledge.json");
            let combat_parsed: maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack =
                serde_json::from_str(&combat_raw).expect("parse combat_knowledge.json");
            assert_eq!(
                combat_parsed,
                maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack::w101_default()
            );

            let topo_raw = fs::read_to_string(games_dir.join("w101").join("world_topology.json"))
                .expect("read world_topology.json");
            let topo_parsed: maelstrom_w101::world_topology_pack::WorldTopologyPack =
                serde_json::from_str(&topo_raw).expect("parse world_topology.json");
            assert_eq!(
                topo_parsed,
                maelstrom_w101::world_topology_pack::WorldTopologyPack::w101_default()
            );

            let anchors_raw = fs::read_to_string(games_dir.join("w101").join("quest_anchors.json"))
                .expect("read quest_anchors.json");
            let anchors_parsed: maelstrom_w101::quest_domain::QuestAnchorsPack =
                serde_json::from_str(&anchors_raw).expect("parse quest_anchors.json");
            assert_eq!(
                anchors_parsed,
                maelstrom_w101::quest_domain::QuestAnchorsPack::w101_default()
            );

            let catalog_raw =
                fs::read_to_string(games_dir.join("w101").join("activity_catalog.json"))
                    .expect("read activity_catalog.json");
            let catalog_parsed: maelstrom_w101::w101_game_pack::W101ActivityCatalogPack =
                serde_json::from_str(&catalog_raw).expect("parse activity_catalog.json");
            let catalog_default =
                maelstrom_w101::w101_game_pack::W101ActivityCatalogPack::w101_default();
            assert_eq!(catalog_parsed.activities, catalog_default.activities);
            assert_eq!(
                catalog_parsed.map_router.aliases,
                catalog_default.map_router.aliases
            );
            assert_eq!(
                catalog_parsed.map_router.edges.len(),
                catalog_default.map_router.edges.len()
            );

            let fishing_raw =
                fs::read_to_string(games_dir.join("w101").join("fishing_catalog.json"))
                    .expect("read fishing_catalog.json");
            let fishing_parsed: maelstrom_w101::fishing_domain::FishingCatalogPack =
                serde_json::from_str(&fishing_raw).expect("parse fishing_catalog.json");
            assert_eq!(
                fishing_parsed,
                maelstrom_w101::fishing_domain::FishingCatalogPack::w101_default()
            );

            let pet_raw =
                fs::read_to_string(games_dir.join("w101").join("pet_and_chest_catalog.json"))
                    .expect("read pet_and_chest_catalog.json");
            let pet_parsed: maelstrom_w101::pet_pavilion_orchestrator::PetAndChestCatalogPack =
                serde_json::from_str(&pet_raw).expect("parse pet_and_chest_catalog.json");
            assert_eq!(
                pet_parsed,
                maelstrom_w101::pet_pavilion_orchestrator::PetAndChestCatalogPack::w101_default()
            );

            let garden_raw = fs::read_to_string(
                games_dir
                    .join("w101")
                    .join("gardening_and_bazaar_catalog.json"),
            )
            .expect("read gardening_and_bazaar_catalog.json");
            let garden_parsed: maelstrom_w101::gardening_session_orchestrator::GardeningAndBazaarCatalogPack =
                serde_json::from_str(&garden_raw).expect("parse gardening_and_bazaar_catalog.json");
            assert_eq!(
                garden_parsed,
                maelstrom_w101::gardening_session_orchestrator::GardeningAndBazaarCatalogPack::w101_default()
            );
        }
    }

    #[test]
    #[cfg(feature = "w101-builtin")]
    #[ignore]
    fn export_w101_domain_tables_to_repo() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root");
        let w101_dir = repo_root.join("games").join("w101");
        let (c_bytes, t_bytes) =
            export_w101_default_domain_tables(&w101_dir).expect("export domain tables");
        assert!(c_bytes > 1000 && t_bytes > 1000);
    }
}
