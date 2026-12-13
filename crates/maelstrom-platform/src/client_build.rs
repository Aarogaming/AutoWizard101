#![forbid(unsafe_code)]
//! `client_build`: Read-only offline client build detection, Tier 0–3 drift classification,
//! and source-tagged drift ledger recording (`PROP-W101-BUILD-REALIGN-01`, Slice S1 / R1 P1 + P4).
//!
//! ## Safety & Authority Boundaries
//! - Reads only bounded files inside a caller-supplied install directory:
//!   - Executable (`<= MAX_EXE_BYTES`) for FIPS 180-4 SHA-256 and [`crate::client_preflight::scan_file`].
//!   - Optional `PatchInfo/LatestFileList.bin` (`<= MAX_LATEST_FILE_LIST_BYTES`) for SHA-256.
//!   - `.wad` archives via `fs::metadata` **only** (size and modification time; never hashes bulk archive contents).
//! - Opens no game process, installs no hook, performs no network calls, writes no installed game
//!   files, and modifies no reviewed build allowlist.
//! - Fails closed on missing install roots, path traversal segments (`..`), absolute relative-path
//!   overrides, or blank reviewed build hashes.
//! - Appends source-tagged drift records into [`crate::replay_index::ReplayIndexStore`] using
//!   [`maelstrom_core::repro_bundle::EpisodeProvenanceHeader`] without introducing a parallel DB.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.client.build-drift",
        inputs: &["install-directory", "baseline"],
        outputs: &["drift-classification", "ledger-entry"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use maelstrom_core::repro_bundle::{EpisodeOutcome, EpisodeProvenanceHeader};
use maelstrom_core::virtual_patch::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::client_preflight;
use crate::replay_index::ReplayIndexStore;

/// Default relative path to the Wizard101 client executable inside an install root.
pub const DEFAULT_W101_EXE_REL_PATH: &str = "Bin/WizardGraphicalClient.exe";

/// Default relative path to the KingsIsle patch file list inside an install root.
pub const DEFAULT_LATEST_FILE_LIST_REL_PATH: &str = "PatchInfo/LatestFileList.bin";

/// Maximum executable file size read into memory for hashing (matches `client_preflight`).
pub const MAX_EXE_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum `LatestFileList.bin` size read into memory for hashing (32 MiB cap).
pub const MAX_LATEST_FILE_LIST_BYTES: u64 = 32 * 1024 * 1024;

/// Upper bound on `.wad` archive metadata entries collected per install scan. The local install
/// listed 2694 archives under `Data/GameData` on 2026-12-02. A scan that would exceed the bound
/// fails; it never classifies from a truncated list.
pub const MAX_WAD_ENTRIES: usize = 16_384;

/// Source tag embedded in every recorded drift ledger entry.
pub const BUILD_DRIFT_SOURCE_TAG: &str = "client_build_detector_v1";

/// Tiered response classification for a candidate client install (`PROP-W101-BUILD-REALIGN-01` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchTier {
    /// Executable SHA-256 matches the reviewed build (unchanged or WAD/asset-only patch).
    Tier0AssetOrUnchanged,
    /// Executable SHA-256 changed, but PE hook signatures still match cleanly (`signatures-match`).
    Tier1ExeRebuiltSignaturesMatch,
    /// Executable SHA-256 changed and hook signature pre-screen failed (layout/signature drift).
    Tier2SignatureOrLayoutDrift,
    /// Executable is not a valid PE with code sections or shows major structural breakage.
    Tier3MajorStructuralChange,
}

impl PatchTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tier0AssetOrUnchanged => "tier0_asset_or_unchanged",
            Self::Tier1ExeRebuiltSignaturesMatch => "tier1_exe_rebuilt_signatures_match",
            Self::Tier2SignatureOrLayoutDrift => "tier2_signature_or_layout_drift",
            Self::Tier3MajorStructuralChange => "tier3_major_structural_change",
        }
    }
}

/// Metadata-only record for one `.wad` archive (never hashes archive bytes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WadMetadataEntry {
    pub file_name: String,
    pub byte_len: u64,
    pub modified_epoch_secs: Option<u64>,
}

/// Read-only snapshot of an installed client directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallBuildSnapshot {
    pub install_root: String,
    pub exe_relative_path: String,
    pub exe_sha256: String,
    pub exe_byte_len: u64,
    pub latest_file_list_sha256: Option<String>,
    pub wad_metadata: Vec<WadMetadataEntry>,
    pub signature_scan_ok: bool,
    pub signature_scan_reason: String,
    pub pe_valid: bool,
}

/// Tier 0–3 classification comparing an [`InstallBuildSnapshot`] against a reviewed build hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildDriftClassification {
    pub tier: PatchTier,
    pub reviewed_exe_sha256: String,
    pub observed: InstallBuildSnapshot,
    pub exe_changed: bool,
    pub latest_file_list_changed: Option<bool>,
    pub wad_changes: Vec<String>,
    pub summary: String,
    pub source_tag: String,
}

fn validate_relative_subpath(rel: &str) -> Result<&Path, String> {
    if rel.trim().is_empty() {
        return Err("exe_relative_path must not be empty".to_string());
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err("exe_relative_path must be relative to install_root".to_string());
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err("exe_relative_path must not contain '..' or root/prefix components".into());
        }
    }
    Ok(p)
}

fn collect_wad_metadata(
    dir: &Path,
    limit: usize,
    out: &mut BTreeMap<String, WadMetadataEntry>,
) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    let unreadable = |e: std::io::Error| format!("wad scan of '{}' failed: {e}", dir.display());
    for entry in fs::read_dir(dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let path = entry.path();
        let is_wad = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("wad"))
            .unwrap_or(false);
        if !is_wad {
            continue;
        }
        let meta = entry.metadata().map_err(unreadable)?;
        if !meta.is_file() {
            continue;
        }
        if out.len() >= limit {
            return Err(format!("install holds more than {limit} wad archives"));
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let modified_epoch_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        out.insert(
            file_name.clone(),
            WadMetadataEntry {
                file_name,
                byte_len: meta.len(),
                modified_epoch_secs,
            },
        );
    }
    Ok(())
}

/// Inspects an installed client directory read-only, hashing the executable and optional
/// `PatchInfo/LatestFileList.bin`, scanning PE hook signatures via `client_preflight::scan_file`,
/// and recording `.wad` archive metadata (size/mtime) without hashing archive contents.
pub fn inspect_install_directory(
    install_root: &Path,
    exe_rel_path: Option<&str>,
) -> Result<InstallBuildSnapshot, String> {
    if !install_root.is_dir() {
        return Err(format!(
            "install_root does not exist or is not a directory: {}",
            install_root.display()
        ));
    }
    let rel_str = exe_rel_path.unwrap_or(DEFAULT_W101_EXE_REL_PATH);
    let rel_path = validate_relative_subpath(rel_str)?;
    let exe_path = install_root.join(rel_path);

    let exe_meta = fs::metadata(&exe_path)
        .map_err(|e| format!("executable unavailable at '{}': {e}", exe_path.display()))?;
    if !exe_meta.is_file() {
        return Err(format!(
            "executable path is not a file: {}",
            exe_path.display()
        ));
    }
    if exe_meta.len() > MAX_EXE_BYTES {
        return Err("executable exceeds MAX_EXE_BYTES budget".to_string());
    }
    let exe_bytes = fs::read(&exe_path)
        .map_err(|e| format!("failed to read executable '{}': {e}", exe_path.display()))?;
    let exe_sha256 = sha256_hex(&exe_bytes);

    let (pe_valid, signature_scan_ok, signature_scan_reason) =
        match client_preflight::scan_file(&exe_path) {
            Ok(scan) => (true, scan.ok, scan.reason.to_string()),
            Err(pe_err) => (false, false, pe_err),
        };

    let lfl_path = install_root.join(DEFAULT_LATEST_FILE_LIST_REL_PATH);
    let latest_file_list_sha256 = if lfl_path.is_file() {
        let meta = fs::metadata(&lfl_path)
            .map_err(|e| format!("LatestFileList.bin metadata failed: {e}"))?;
        if meta.len() > MAX_LATEST_FILE_LIST_BYTES {
            return Err("LatestFileList.bin exceeds MAX_LATEST_FILE_LIST_BYTES budget".to_string());
        }
        let bytes =
            fs::read(&lfl_path).map_err(|e| format!("LatestFileList.bin read failed: {e}"))?;
        Some(sha256_hex(&bytes))
    } else {
        None
    };

    let mut wad_map = BTreeMap::new();
    collect_wad_metadata(
        &install_root.join("Data").join("GameData"),
        MAX_WAD_ENTRIES,
        &mut wad_map,
    )?;
    collect_wad_metadata(install_root, MAX_WAD_ENTRIES, &mut wad_map)?;
    let wad_metadata: Vec<WadMetadataEntry> = wad_map.into_values().collect();

    Ok(InstallBuildSnapshot {
        install_root: install_root.to_string_lossy().into_owned(),
        exe_relative_path: rel_str.to_string(),
        exe_sha256,
        exe_byte_len: exe_meta.len(),
        latest_file_list_sha256,
        wad_metadata,
        signature_scan_ok,
        signature_scan_reason,
        pe_valid,
    })
}

/// Classifies an [`InstallBuildSnapshot`] into Tier 0–3 relative to `reviewed_exe_sha256`
/// and an optional prior baseline snapshot (for WAD/file-list delta attribution).
pub fn classify_build_drift(
    observed: InstallBuildSnapshot,
    reviewed_exe_sha256: &str,
    baseline: Option<&InstallBuildSnapshot>,
) -> Result<BuildDriftClassification, String> {
    let reviewed = reviewed_exe_sha256.trim();
    if reviewed.is_empty() {
        return Err("reviewed_exe_sha256 must not be empty".to_string());
    }
    // The summary slices this by byte index, and it arrives from pipe and MCP callers.
    if !reviewed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("reviewed_exe_sha256 must be hexadecimal".to_string());
    }

    let exe_changed = !observed.exe_sha256.eq_ignore_ascii_case(reviewed);
    let latest_file_list_changed =
        baseline.map(|base| base.latest_file_list_sha256 != observed.latest_file_list_sha256);

    let mut wad_changes = Vec::new();
    if let Some(base) = baseline {
        let base_map: BTreeMap<&str, &WadMetadataEntry> = base
            .wad_metadata
            .iter()
            .map(|w| (w.file_name.as_str(), w))
            .collect();
        let obs_map: BTreeMap<&str, &WadMetadataEntry> = observed
            .wad_metadata
            .iter()
            .map(|w| (w.file_name.as_str(), w))
            .collect();
        for (name, obs_w) in &obs_map {
            match base_map.get(name) {
                None => wad_changes.push(format!("added:{name}")),
                Some(base_w) if *base_w != *obs_w => wad_changes.push(format!("changed:{name}")),
                Some(_) => {}
            }
        }
        for name in base_map.keys() {
            if !obs_map.contains_key(name) {
                wad_changes.push(format!("removed:{name}"));
            }
        }
    }

    let tier = if !observed.pe_valid {
        PatchTier::Tier3MajorStructuralChange
    } else if !exe_changed {
        PatchTier::Tier0AssetOrUnchanged
    } else if observed.signature_scan_ok {
        PatchTier::Tier1ExeRebuiltSignaturesMatch
    } else {
        PatchTier::Tier2SignatureOrLayoutDrift
    };

    let summary = match tier {
        PatchTier::Tier0AssetOrUnchanged => {
            if baseline.is_none() {
                format!(
                    "Tier 0: executable SHA-256 ({}) matches reviewed build; no baseline, so asset drift was not checked.",
                    &observed.exe_sha256[..12.min(observed.exe_sha256.len())]
                )
            } else if wad_changes.is_empty() && latest_file_list_changed != Some(true) {
                format!(
                    "Tier 0: executable SHA-256 ({}) matches reviewed build with no asset drift.",
                    &observed.exe_sha256[..12.min(observed.exe_sha256.len())]
                )
            } else {
                format!(
                    "Tier 0: executable SHA-256 matches reviewed build; asset-only drift ({} WAD metadata change(s)).",
                    wad_changes.len()
                )
            }
        }
        PatchTier::Tier1ExeRebuiltSignaturesMatch => format!(
            "Tier 1: executable SHA-256 changed ({} != {}) but PE hook signatures still match; candidate for Gate-1 review (not auto-promoted).",
            &observed.exe_sha256[..12.min(observed.exe_sha256.len())],
            &reviewed[..12.min(reviewed.len())]
        ),
        PatchTier::Tier2SignatureOrLayoutDrift => format!(
            "Tier 2: executable SHA-256 changed and PE hook pre-screen failed ({}); degrade hooks to NeedsRecheck until layout diff & review pass.",
            observed.signature_scan_reason
        ),
        PatchTier::Tier3MajorStructuralChange => format!(
            "Tier 3: executable failed PE structural validation ({}); halt client-side hooks and fall back to UI-only mode.",
            observed.signature_scan_reason
        ),
    };

    Ok(BuildDriftClassification {
        tier,
        reviewed_exe_sha256: reviewed.to_string(),
        observed,
        exe_changed,
        latest_file_list_changed,
        wad_changes,
        summary,
        source_tag: BUILD_DRIFT_SOURCE_TAG.to_string(),
    })
}

/// Upper bound on a stored baseline snapshot (the local install's is about 0.3 MB).
pub const MAX_BASELINE_BYTES: u64 = 4 * 1024 * 1024;

/// Changed archive names listed in a status report; the total is always reported.
pub const MAX_LISTED_WAD_CHANGES: usize = 64;

/// Bounded answer to a `client-build-status` query. A full [`InstallBuildSnapshot`] of the local
/// install carries 2694 WAD entries (about 306 KB of JSON on 2026-12-02), more than one 256 KiB
/// pipe frame, so only counts and the first changed names travel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildStatusReport {
    pub tier: PatchTier,
    pub reviewed_exe_sha256: String,
    pub exe_sha256: String,
    pub exe_relative_path: String,
    pub exe_byte_len: u64,
    pub exe_changed: bool,
    pub latest_file_list_sha256: Option<String>,
    pub wad_count: usize,
    /// `true` only when a baseline of the reviewed build was compared.
    pub baseline_checked: bool,
    /// Why a stored baseline was not used.
    pub baseline_note: Option<String>,
    pub latest_file_list_changed: Option<bool>,
    /// `None` when no baseline was compared, which is not the same as zero changes.
    pub wad_change_count: Option<usize>,
    pub wad_changes: Vec<String>,
    pub pe_valid: bool,
    pub signature_scan_ok: bool,
    pub signature_scan_reason: String,
    pub summary: String,
    pub source_tag: String,
}

/// Where the baseline for one install lives under a Maelstrom data root.
pub fn baseline_path(data_root: &Path, install_root: &Path) -> PathBuf {
    let key = install_root
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    data_root.join("client-build").join(format!(
        "baseline-{}.json",
        &sha256_hex(key.as_bytes())[..16]
    ))
}

/// Default SQLite drift-ledger path under a Maelstrom data root when no shared
/// [`ReplayIndexStore`] path is already bound.
pub fn drift_ledger_path(data_root: &Path) -> PathBuf {
    data_root.join("client-build").join("drift-ledger.sqlite")
}

fn load_baseline(path: &Path) -> Result<Option<InstallBuildSnapshot>, String> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("baseline unavailable '{}': {e}", path.display())),
    };
    if !meta.is_file() || meta.len() > MAX_BASELINE_BYTES {
        return Err(format!(
            "baseline is not a bounded file: {}",
            path.display()
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("baseline read failed: {e}"))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("baseline is not a build snapshot: {e}"))
}

fn status_report(
    observed: InstallBuildSnapshot,
    reviewed_exe_sha256: &str,
    baseline: Option<InstallBuildSnapshot>,
) -> Result<BuildStatusReport, String> {
    // A baseline describes the reviewed build's files; any other one would hide or invent drift.
    let (baseline, baseline_note) = match baseline {
        Some(base)
            if !base
                .exe_sha256
                .eq_ignore_ascii_case(reviewed_exe_sha256.trim()) =>
        {
            (
                None,
                Some(
                    "stored baseline belongs to a different executable than the reviewed one"
                        .into(),
                ),
            )
        }
        Some(base) if base.exe_relative_path != observed.exe_relative_path => (
            None,
            Some("stored baseline was captured from a different executable path".into()),
        ),
        other => (other, None),
    };
    let drift = classify_build_drift(observed, reviewed_exe_sha256, baseline.as_ref())?;
    let baseline_checked = baseline.is_some();
    let wad_change_count = baseline_checked.then_some(drift.wad_changes.len());
    let mut wad_changes = drift.wad_changes;
    wad_changes.truncate(MAX_LISTED_WAD_CHANGES);
    Ok(BuildStatusReport {
        tier: drift.tier,
        reviewed_exe_sha256: drift.reviewed_exe_sha256,
        exe_sha256: drift.observed.exe_sha256,
        exe_relative_path: drift.observed.exe_relative_path,
        exe_byte_len: drift.observed.exe_byte_len,
        exe_changed: drift.exe_changed,
        latest_file_list_sha256: drift.observed.latest_file_list_sha256,
        wad_count: drift.observed.wad_metadata.len(),
        baseline_checked,
        baseline_note,
        latest_file_list_changed: drift.latest_file_list_changed,
        wad_change_count,
        wad_changes,
        pe_valid: drift.observed.pe_valid,
        signature_scan_ok: drift.observed.signature_scan_ok,
        signature_scan_reason: drift.observed.signature_scan_reason,
        summary: drift.summary,
        source_tag: drift.source_tag,
    })
}

/// Inspects an install read-only and classifies it against `reviewed_exe_sha256`. Asset drift is
/// checked only when `baseline` names a stored snapshot of the reviewed build; a missing file
/// means unchecked, an unreadable one fails the query. Nothing is written.
pub fn read_build_status(
    install_root: &Path,
    exe_rel_path: Option<&str>,
    reviewed_exe_sha256: &str,
    baseline: Option<&Path>,
) -> Result<BuildStatusReport, String> {
    let stored = match baseline {
        Some(path) => load_baseline(path)?,
        None => None,
    };
    let observed = inspect_install_directory(install_root, exe_rel_path)?;
    status_report(observed, reviewed_exe_sha256, stored)
}

/// Stores the current install as the asset baseline at `path`. Refused unless the executable is
/// the reviewed one, and an existing baseline is replaced only when `replace` is set, so drift
/// is never absorbed by accident.
pub fn capture_baseline(
    install_root: &Path,
    exe_rel_path: Option<&str>,
    reviewed_exe_sha256: &str,
    path: &Path,
    replace: bool,
) -> Result<BuildStatusReport, String> {
    let observed = inspect_install_directory(install_root, exe_rel_path)?;
    if !observed
        .exe_sha256
        .eq_ignore_ascii_case(reviewed_exe_sha256.trim())
    {
        return Err(format!(
            "baseline refused: installed executable {} is not the reviewed build",
            observed.exe_sha256
        ));
    }
    if path.exists() && !replace {
        return Err("baseline already exists; pass replace to overwrite it".to_string());
    }
    let bytes = serde_json::to_vec(&observed).map_err(|e| format!("encode baseline: {e}"))?;
    if bytes.len() as u64 > MAX_BASELINE_BYTES {
        return Err("snapshot exceeds MAX_BASELINE_BYTES".to_string());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create baseline directory: {e}"))?;
    }
    let staged = path.with_extension("json.tmp");
    fs::write(&staged, &bytes).map_err(|e| format!("write baseline: {e}"))?;
    fs::rename(&staged, path).map_err(|e| format!("publish baseline: {e}"))?;
    status_report(observed.clone(), reviewed_exe_sha256, Some(observed))
}

/// Appends one source-tagged build-drift record into [`ReplayIndexStore`] (`episodes` table)
/// using [`EpisodeProvenanceHeader`], returning the stored header for receipts.
pub fn record_build_drift_entry(
    index: &ReplayIndexStore,
    workspace_slug: &str,
    classification: &BuildDriftClassification,
    now_ms: u64,
) -> Result<EpisodeProvenanceHeader, String> {
    if workspace_slug.trim().is_empty() {
        return Err("workspace_slug must not be empty".to_string());
    }
    let short_sha: String = classification
        .observed
        .exe_sha256
        .chars()
        .take(12)
        .collect();
    let episode_id = format!("build-drift-{short_sha}-{now_ms}");
    let outcome = match classification.tier {
        PatchTier::Tier0AssetOrUnchanged => EpisodeOutcome::Success,
        PatchTier::Tier1ExeRebuiltSignaturesMatch
        | PatchTier::Tier2SignatureOrLayoutDrift
        | PatchTier::Tier3MajorStructuralChange => EpisodeOutcome::Snag,
    };
    let header = EpisodeProvenanceHeader {
        episode_id,
        pack_version: classification.source_tag.clone(),
        game_build: classification.observed.exe_sha256.clone(),
        lighting_regime: classification.tier.as_str().to_string(),
        p99_latency_ms: 0.0,
        outcome,
        bytes: classification.observed.exe_byte_len,
        last_accessed_ms: now_ms,
        pinned_golden: false,
    };
    let tag = format!(
        "{}|tier={}|exe_changed={}|sig_ok={}|reason={}",
        classification.source_tag,
        classification.tier.as_str(),
        classification.exe_changed,
        classification.observed.signature_scan_ok,
        classification.observed.signature_scan_reason,
    );
    index.upsert_episode(workspace_slug, &header, Some(&tag))?;
    Ok(header)
}

/// Appends one source-tagged build-drift record from a bounded [`BuildStatusReport`] into
/// [`ReplayIndexStore`] (`episodes` table), marking both executable drift (Tier 1–3) and
/// baseline-detected WAD asset drift (`wad_change_count > 0`) as [`EpisodeOutcome::Snag`].
pub fn record_build_status_report_entry(
    index: &ReplayIndexStore,
    workspace_slug: &str,
    report: &BuildStatusReport,
    now_ms: u64,
) -> Result<EpisodeProvenanceHeader, String> {
    if workspace_slug.trim().is_empty() {
        return Err("workspace_slug must not be empty".to_string());
    }
    let short_sha: String = report.exe_sha256.chars().take(12).collect();
    let episode_id = format!("build-drift-{short_sha}-{now_ms}");
    let asset_drifted = report.wad_change_count.is_some_and(|n| n > 0);
    let outcome = if report.tier != PatchTier::Tier0AssetOrUnchanged || asset_drifted {
        EpisodeOutcome::Snag
    } else {
        EpisodeOutcome::Success
    };
    let header = EpisodeProvenanceHeader {
        episode_id,
        pack_version: report.source_tag.clone(),
        game_build: report.exe_sha256.clone(),
        lighting_regime: report.tier.as_str().to_string(),
        p99_latency_ms: 0.0,
        outcome,
        bytes: report.exe_byte_len,
        last_accessed_ms: now_ms,
        // The ledger may share the replay database, whose TTL purge drops unpinned episodes.
        // Drift is history and is pinned; unchanged checks are routine and may expire.
        pinned_golden: outcome == EpisodeOutcome::Snag,
    };
    let wad_delta_str = report
        .wad_change_count
        .map(|n| n.to_string())
        .unwrap_or_else(|| "unchecked".to_string());
    let tag = format!(
        "{}|tier={}|exe_changed={}|sig_ok={}|baseline_checked={}|wad_changes={}|reason={}",
        report.source_tag,
        report.tier.as_str(),
        report.exe_changed,
        report.signature_scan_ok,
        report.baseline_checked,
        wad_delta_str,
        report.signature_scan_reason
    );
    index.upsert_episode(workspace_slug, &header, Some(&tag))?;
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_preflight::{ROOT_ENTRY, ROOT_PATTERN, SCRATCH_PATTERN, SCRATCH_SIZE};

    fn synthetic_pe(code: &[u8]) -> Vec<u8> {
        let mut data = vec![0u8; 0x58 + 40 + code.len()];
        data[..2].copy_from_slice(b"MZ");
        data[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        data[0x40..0x44].copy_from_slice(b"PE\0\0");
        data[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        let table = 0x58;
        data[table..table + 5].copy_from_slice(b".text");
        data[table + 8..table + 12].copy_from_slice(&(code.len() as u32).to_le_bytes());
        data[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        data[table + 16..table + 20].copy_from_slice(&(code.len() as u32).to_le_bytes());
        data[table + 20..table + 24].copy_from_slice(&((table + 40) as u32).to_le_bytes());
        data[table + 36..table + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        data[table + 40..].copy_from_slice(code);
        data
    }

    fn pe_with_matching_signatures(extra_tail_byte: u8) -> Vec<u8> {
        let mut code = vec![0x90u8; SCRATCH_SIZE + 256];
        code[16..16 + ROOT_PATTERN.len()].copy_from_slice(ROOT_PATTERN);
        code[16..16 + ROOT_ENTRY.len()].copy_from_slice(ROOT_ENTRY);
        code[128..128 + SCRATCH_PATTERN.len()].copy_from_slice(SCRATCH_PATTERN);
        code.push(extra_tail_byte);
        synthetic_pe(&code)
    }

    fn create_synthetic_install(root: &Path, exe_bytes: &[u8], wad_bytes: &[u8], lfl_bytes: &[u8]) {
        fs::create_dir_all(root.join("Bin")).expect("mkdir Bin");
        fs::create_dir_all(root.join("PatchInfo")).expect("mkdir PatchInfo");
        fs::create_dir_all(root.join("Data").join("GameData")).expect("mkdir GameData");
        fs::write(root.join(DEFAULT_W101_EXE_REL_PATH), exe_bytes).expect("write exe");
        fs::write(root.join(DEFAULT_LATEST_FILE_LIST_REL_PATH), lfl_bytes).expect("write lfl");
        fs::write(
            root.join("Data").join("GameData").join("Root.wad"),
            wad_bytes,
        )
        .expect("write wad");
    }

    #[test]
    fn drift_ledger_entries_survive_the_replay_purge_and_routine_checks_do_not() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = ReplayIndexStore::open(&tmp.path().join("ledger.sqlite")).expect("open");
        let unchanged = BuildStatusReport {
            tier: PatchTier::Tier0AssetOrUnchanged,
            reviewed_exe_sha256: "a".repeat(64),
            exe_sha256: "a".repeat(64),
            exe_relative_path: DEFAULT_W101_EXE_REL_PATH.to_string(),
            exe_byte_len: 1,
            exe_changed: false,
            latest_file_list_sha256: None,
            wad_count: 1,
            baseline_checked: true,
            baseline_note: None,
            latest_file_list_changed: None,
            wad_change_count: Some(0),
            wad_changes: Vec::new(),
            pe_valid: true,
            signature_scan_ok: true,
            signature_scan_reason: String::new(),
            summary: String::new(),
            source_tag: "test".to_string(),
        };
        let mut drifted = unchanged.clone();
        drifted.wad_change_count = Some(1);
        record_build_status_report_entry(&store, "w101", &unchanged, 1_000).expect("unchanged");
        let kept = record_build_status_report_entry(&store, "w101", &drifted, 2_000)
            .expect("drifted")
            .episode_id;

        assert_eq!(store.purge_expired_episodes(10_000, 1).expect("purge"), 1);
        let rows = store
            .query_by_workspace_and_hypothesis("w101", None)
            .expect("query");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].episode_id, kept);
    }

    #[test]
    fn synthetic_install_classifies_tier0_wad_only_tier1_exe_sig_match_tier2_sig_mismatch_and_tier3_corrupt(
    ) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let install = tmp.path().join("w101");

        // Baseline reviewed build (matching hook signatures).
        let base_exe = pe_with_matching_signatures(0x90);
        create_synthetic_install(&install, &base_exe, b"wad-v1", b"filelist-v1");
        let baseline = inspect_install_directory(&install, None).expect("baseline inspect");
        assert!(baseline.pe_valid);
        assert!(baseline.signature_scan_ok);
        assert_eq!(baseline.wad_metadata.len(), 1);
        assert_eq!(baseline.wad_metadata[0].file_name, "Root.wad");
        let reviewed_hash = baseline.exe_sha256.clone();

        // 1. WAD-only + LatestFileList change -> Tier 0!
        fs::write(
            install.join("Data").join("GameData").join("Root.wad"),
            b"wad-v2-larger-patch",
        )
        .expect("update wad");
        fs::write(
            install.join(DEFAULT_LATEST_FILE_LIST_REL_PATH),
            b"filelist-v2",
        )
        .expect("update lfl");
        let snap_t0 = inspect_install_directory(&install, None).expect("t0 inspect");
        let cls_t0 =
            classify_build_drift(snap_t0, &reviewed_hash, Some(&baseline)).expect("t0 classify");
        assert_eq!(cls_t0.tier, PatchTier::Tier0AssetOrUnchanged);
        assert!(!cls_t0.exe_changed);
        assert_eq!(cls_t0.latest_file_list_changed, Some(true));
        assert_eq!(cls_t0.wad_changes, vec!["changed:Root.wad"]);

        // 2. Rebuilt executable (new hash) with unchanged hook signatures -> Tier 1!
        let rebuilt_exe = pe_with_matching_signatures(0xCC);
        fs::write(install.join(DEFAULT_W101_EXE_REL_PATH), &rebuilt_exe).expect("write t1 exe");
        let snap_t1 = inspect_install_directory(&install, None).expect("t1 inspect");
        assert_ne!(snap_t1.exe_sha256, reviewed_hash);
        let cls_t1 =
            classify_build_drift(snap_t1, &reviewed_hash, Some(&baseline)).expect("t1 classify");
        assert_eq!(cls_t1.tier, PatchTier::Tier1ExeRebuiltSignaturesMatch);
        assert!(cls_t1.exe_changed);
        assert!(cls_t1.observed.signature_scan_ok);

        // 3. Rebuilt executable whose hook signatures fail -> Tier 2!
        let broken_sig_exe = synthetic_pe(&vec![0x90u8; 256]);
        fs::write(install.join(DEFAULT_W101_EXE_REL_PATH), &broken_sig_exe).expect("write t2 exe");
        let snap_t2 = inspect_install_directory(&install, None).expect("t2 inspect");
        let cls_t2 =
            classify_build_drift(snap_t2, &reviewed_hash, Some(&baseline)).expect("t2 classify");
        assert_eq!(cls_t2.tier, PatchTier::Tier2SignatureOrLayoutDrift);
        assert!(cls_t2.exe_changed);
        assert!(!cls_t2.observed.signature_scan_ok);

        // 4. Non-PE / corrupt executable -> Tier 3!
        fs::write(install.join(DEFAULT_W101_EXE_REL_PATH), b"not-a-pe-binary")
            .expect("write t3 exe");
        let snap_t3 = inspect_install_directory(&install, None).expect("t3 inspect");
        let cls_t3 =
            classify_build_drift(snap_t3, &reviewed_hash, Some(&baseline)).expect("t3 classify");
        assert_eq!(cls_t3.tier, PatchTier::Tier3MajorStructuralChange);

        // 5. Drift ledger recording into ReplayIndexStore persists source-tagged entries.
        let db_path = tmp.path().join("drift_index.sqlite");
        let store = ReplayIndexStore::open(&db_path).expect("open sqlite");
        let header = record_build_drift_entry(&store, "w101", &cls_t2, 1_764_735_000_000)
            .expect("record drift");
        assert!(header.episode_id.starts_with("build-drift-"));
        let rows = store
            .query_by_workspace_and_hypothesis("w101", None)
            .expect("query");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].episode_id, header.episode_id);
        assert!(rows[0]
            .ach_hypothesis
            .as_deref()
            .unwrap_or("")
            .contains("client_build_detector_v1|tier=tier2_signature_or_layout_drift"));
    }

    #[test]
    fn large_installs_are_listed_whole_and_missing_baselines_claim_nothing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let exe = pe_with_matching_signatures(0x90);
        create_synthetic_install(tmp.path(), &exe, b"wad", b"lfl");
        let game_data = tmp.path().join("Data").join("GameData");
        for index in 0..600 {
            fs::write(game_data.join(format!("Zone{index:04}.wad")), b"z").expect("wad");
        }
        let snap = inspect_install_directory(tmp.path(), None).expect("inspect");
        assert_eq!(snap.wad_metadata.len(), 601);

        let mut out = BTreeMap::new();
        assert!(collect_wad_metadata(&game_data, 600, &mut out).is_err());

        let report = read_build_status(tmp.path(), None, &snap.exe_sha256, None).expect("status");
        assert!(!report.baseline_checked && report.wad_change_count.is_none());
        assert_eq!(report.wad_count, 601);
        assert!(!report.exe_changed);
        let json = serde_json::to_string(&report).expect("encode");
        assert!(json.len() < 2_048 && !json.contains("Zone0000"), "{json}");
        // A non-hex reviewed value is refused rather than sliced.
        assert!(read_build_status(tmp.path(), None, "aaaaaaaaaaa\u{e9}", None).is_err());

        let store = tmp.path().join("data");
        let path = baseline_path(&store, tmp.path());
        let sha = snap.exe_sha256.clone();
        let status = |reviewed: &str| read_build_status(tmp.path(), None, reviewed, Some(&path));
        assert!(!status(&sha).expect("no file yet").baseline_checked);
        assert!(capture_baseline(tmp.path(), None, "0000", &path, false).is_err());
        assert!(!path.exists());
        capture_baseline(tmp.path(), None, &sha, &path, false).expect("capture");
        let clean = status(&sha).expect("clean");
        assert_eq!(
            (clean.baseline_checked, clean.wad_change_count),
            (true, Some(0))
        );

        for index in 0..100 {
            fs::write(game_data.join(format!("Zone{index:04}.wad")), b"zz").expect("patch");
        }
        let drifted = status(&sha).expect("drifted");
        assert_eq!(drifted.wad_change_count, Some(100));
        assert_eq!(drifted.wad_changes.len(), MAX_LISTED_WAD_CHANGES);
        assert!(capture_baseline(tmp.path(), None, &sha, &path, false).is_err());
        assert_eq!(status(&sha).expect("kept").wad_change_count, Some(100));
        // A baseline of some other executable is reported as unused, never compared.
        let other = status("0000").expect("other reviewed build");
        assert!(!other.baseline_checked && other.baseline_note.is_some());
        capture_baseline(tmp.path(), None, &sha, &path, true).expect("replace");
        assert_eq!(status(&sha).expect("replaced").wad_change_count, Some(0));
        fs::write(&path, b"not json").expect("corrupt");
        assert!(status(&sha).is_err());

        let reviewed = snap.exe_sha256.clone();
        let unbased = classify_build_drift(snap.clone(), &reviewed, None).expect("classify");
        assert!(unbased.summary.contains("asset drift was not checked"));
        let based = classify_build_drift(snap.clone(), &reviewed, Some(&snap)).expect("classify");
        assert!(based.summary.contains("no asset drift"));
    }

    #[test]
    fn path_traversal_and_blank_reviewed_hash_fail_closed() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert!(inspect_install_directory(tmp.path(), Some("../escape.exe")).is_err());
        assert!(inspect_install_directory(&tmp.path().join("missing"), None).is_err());

        let base_exe = pe_with_matching_signatures(0x90);
        create_synthetic_install(tmp.path(), &base_exe, b"wad", b"lfl");
        let snap = inspect_install_directory(tmp.path(), None).expect("snap");
        assert!(classify_build_drift(snap, "   ", None).is_err());
    }
}
