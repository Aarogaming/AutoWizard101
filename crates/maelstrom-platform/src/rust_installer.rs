//! `rust_installer`: Pure-Rust per-user installer & SHA-256 manifest verifier,
//! replacing C#'s `Installer/InstallEngine.cs` without any Python runtime dependency.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.install.per-user",
        inputs: &["install-manifest"],
        outputs: &["installed-payload", "verify-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::client_preflight::sha256_hex;

pub const INSTALL_MANIFEST_NAME: &str = "maelstrom-install.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallFileEntry {
    pub relative_path: String,
    pub sha256_hex: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallManifest {
    pub schema_version: u32,
    pub app_name: String,
    pub version: String,
    pub files: Vec<InstallFileEntry>,
}

/// Stages a Pure-Rust per-user installation into `target_dir` (`bin/`, `games/`, `data/`),
/// hashing every staged file and writing `maelstrom-install.json`.
pub fn stage_per_user_install(
    source_files: &[(&Path, &str)],
    target_dir: &Path,
    version: &str,
) -> Result<InstallManifest, String> {
    if version.trim().is_empty() {
        return Err("version must not be empty".into());
    }
    fs::create_dir_all(target_dir)
        .map_err(|e| format!("create install dir {}: {e}", target_dir.display()))?;
    fs::create_dir_all(target_dir.join("data")).map_err(|e| format!("create data dir: {e}"))?;
    fs::create_dir_all(target_dir.join("games")).map_err(|e| format!("create games dir: {e}"))?;

    let mut entries = Vec::with_capacity(source_files.len());
    for (src_path, rel) in source_files {
        if rel.trim().is_empty() || rel.contains("..") || Path::new(rel).is_absolute() {
            return Err(format!("invalid relative install path '{rel}'"));
        }
        let bytes =
            fs::read(src_path).map_err(|e| format!("read source {}: {e}", src_path.display()))?;
        let dst_path = target_dir.join(rel);
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create parent {}: {e}", parent.display()))?;
        }
        fs::write(&dst_path, &bytes).map_err(|e| format!("write {}: {e}", dst_path.display()))?;
        entries.push(InstallFileEntry {
            relative_path: rel.replace('\\', "/"),
            sha256_hex: sha256_hex(&bytes),
            size_bytes: bytes.len() as u64,
        });
    }

    let manifest = InstallManifest {
        schema_version: 1,
        app_name: "Maelstrom".into(),
        version: version.to_string(),
        files: entries,
    };
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("serialize install manifest: {e}"))?;
    fs::write(target_dir.join(INSTALL_MANIFEST_NAME), manifest_json)
        .map_err(|e| format!("write {INSTALL_MANIFEST_NAME}: {e}"))?;
    Ok(manifest)
}

/// Verifies every file listed in `<target_dir>/maelstrom-install.json` against its SHA-256 digest.
pub fn verify_per_user_install(target_dir: &Path) -> Result<InstallManifest, String> {
    let manifest_path = target_dir.join(INSTALL_MANIFEST_NAME);
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
    let manifest: InstallManifest =
        serde_json::from_str(&raw).map_err(|e| format!("parse {INSTALL_MANIFEST_NAME}: {e}"))?;
    for entry in &manifest.files {
        let p = target_dir.join(&entry.relative_path);
        let bytes = fs::read(&p).map_err(|e| format!("missing/unreadable {}: {e}", p.display()))?;
        if bytes.len() as u64 != entry.size_bytes {
            return Err(format!(
                "size mismatch for {}: {} != {}",
                entry.relative_path,
                bytes.len(),
                entry.size_bytes
            ));
        }
        let actual_sha = sha256_hex(&bytes);
        if !actual_sha.eq_ignore_ascii_case(&entry.sha256_hex) {
            return Err(format!(
                "sha256 mismatch for {}: {} != {}",
                entry.relative_path, actual_sha, entry.sha256_hex
            ));
        }
    }
    Ok(manifest)
}

/// Removes installed payload files listed in `maelstrom-install.json` (preserving `data/`).
pub fn uninstall_per_user_install(target_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let manifest = verify_per_user_install(target_dir)?;
    let mut removed = Vec::new();
    for entry in &manifest.files {
        let p = target_dir.join(&entry.relative_path);
        if p.exists() {
            fs::remove_file(&p).map_err(|e| format!("remove {}: {e}", p.display()))?;
            removed.push(p);
        }
    }
    let manifest_path = target_dir.join(INSTALL_MANIFEST_NAME);
    if manifest_path.exists() {
        fs::remove_file(&manifest_path)
            .map_err(|e| format!("remove {}: {e}", manifest_path.display()))?;
        removed.push(manifest_path);
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_verify_and_uninstall_per_user_install() {
        let src_dir = tempfile::tempdir().expect("src");
        let dst_dir = tempfile::tempdir().expect("dst");
        let exe_src = src_dir.path().join("maelstrom-runner.exe");
        fs::write(&exe_src, b"PE-DUMMY-BINARY").expect("write src");

        let manifest = stage_per_user_install(
            &[(exe_src.as_path(), "bin/maelstrom-runner.exe")],
            dst_dir.path(),
            "0.9.0-rust",
        )
        .expect("stage");
        assert_eq!(manifest.files.len(), 1);
        assert!(dst_dir.path().join("data").is_dir());
        assert!(dst_dir.path().join("games").is_dir());

        let verified = verify_per_user_install(dst_dir.path()).expect("verify");
        assert_eq!(verified.version, "0.9.0-rust");

        // Tampering fails closed.
        let installed_bin = dst_dir.path().join("bin/maelstrom-runner.exe");
        fs::write(&installed_bin, b"TAMPERED").expect("tamper");
        assert!(verify_per_user_install(dst_dir.path()).is_err());

        // Restore and uninstall cleanly.
        fs::write(&installed_bin, b"PE-DUMMY-BINARY").expect("restore");
        let removed = uninstall_per_user_install(dst_dir.path()).expect("uninstall");
        assert_eq!(removed.len(), 2);
        assert!(!installed_bin.exists());
        assert!(dst_dir.path().join("data").is_dir());
    }
}
