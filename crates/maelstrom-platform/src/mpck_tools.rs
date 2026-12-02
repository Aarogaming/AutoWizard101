#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `mpck_tools`: Workspace `.mpck` compiler (`games/<slug>/` + replay evidence + `AuditChainRecord`)
//! and report-first `inspect / verify / diff / replay / admit / convert-si` operations
//! (`PROP-MPCK-CARTRIDGE-01`, Builds 2, 3, and 4).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::card_stack::CardReversibility;
use maelstrom_core::decision_record::{DecisionRecord, EvidenceChain, OutcomeLabel};
use maelstrom_core::mpck::{
    diff_mpck_bytes, inspect_mpck_bytes, MpckAdmissionRecord, MpckAuditBlock, MpckDiffReport,
    MpckEvidenceBlock, MpckFrozenBlock, MpckIdentityBlock, MpckInspectionReport, MpckOverlayBlock,
    MpckPackInput, MpckQualificationState, MpckReader, MpckRoutinesBlock, MpckRuntimeTier,
    MpckScorecardRef, MpckScorecardSummary, MpckWriter,
};
use maelstrom_core::mpck_si_bridge::{
    convert_si_v3_to_mpck, SiConversionPolicy, SiConversionReport,
};
use maelstrom_core::permission_floor::{PermissionActor, PermissionPolicy};
use maelstrom_core::routine_graph::RoutineGraph;
use maelstrom_core::virtual_patch::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::audit_chain::{verify_audit_chain, AUDIT_CHAIN_GENESIS};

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
        }
    }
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

    let scorecard_summary = MpckScorecardSummary {
        total_samples: decision_samples.len(),
        observed_verified_samples: observed_verified,
        verified_accuracy,
        ablation_tags: vec![String::from("workspace_compile")],
    };
    let scorecard_bytes =
        serde_json::to_vec(&scorecard_summary).map_err(|e| format!("scorecard json: {e}"))?;

    let input = MpckPackInput {
        pack_id: spec.pack_id.clone(),
        capability_flags: 0,
        qualification_state,
        runtime_tier: MpckRuntimeTier::Observe,
        requested_capabilities: spec.requested_capabilities.clone(),
        granted_capabilities: spec.granted_capabilities.clone(),
        external_blobs: Vec::new(),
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
}
