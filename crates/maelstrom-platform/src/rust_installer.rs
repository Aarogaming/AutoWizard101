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
use std::path::{Component, Path, PathBuf};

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

/// Validates a relative install manifest path (`stage`/`verify`/`uninstall`).
///
/// Rejects empty strings, drive/colon prefixes, root-relative Windows paths (`/foo`, `\foo`),
/// `.` / `..` components, `maelstrom-install.json` itself, and any target inside user `data/`.
fn validate_install_relative_path(rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
    {
        return Err(format!("invalid relative install path '{rel}'"));
    }
    let mut normalized = PathBuf::new();
    let mut first_component: Option<String> = None;
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let seg_str = seg.to_string_lossy();
                if first_component.is_none() {
                    first_component = Some(seg_str.to_ascii_lowercase());
                }
                normalized.push(seg);
            }
            _ => return Err(format!("invalid relative install path '{rel}'")),
        }
    }
    let Some(first) = first_component else {
        return Err(format!("invalid relative install path '{rel}'"));
    };
    if first == "data" || first.eq_ignore_ascii_case(INSTALL_MANIFEST_NAME) {
        return Err(format!(
            "install payload path '{rel}' cannot target protected data/ or manifest"
        ));
    }
    Ok(normalized)
}

/// Resolves an already-validated payload path inside `target_dir`, refusing symlinks and escapes.
fn resolve_contained_install_file(target_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean_rel = validate_install_relative_path(rel)?;
    let canon_root = fs::canonicalize(target_dir)
        .map_err(|e| format!("canonicalize install root {}: {e}", target_dir.display()))?;
    let path = target_dir.join(&clean_rel);
    let meta = fs::symlink_metadata(&path)
        .map_err(|e| format!("missing/unreadable {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("refusing symlink in install payload '{rel}'"));
    }
    let canon_path =
        fs::canonicalize(&path).map_err(|e| format!("canonicalize {}: {e}", path.display()))?;
    if !canon_path.starts_with(&canon_root) {
        return Err(format!("install payload path '{rel}' escapes target_dir"));
    }
    Ok(canon_path)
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
        let clean_rel = validate_install_relative_path(rel)?;
        let bytes =
            fs::read(src_path).map_err(|e| format!("read source {}: {e}", src_path.display()))?;
        let dst_path = target_dir.join(&clean_rel);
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
        let p = resolve_contained_install_file(target_dir, &entry.relative_path)?;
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
        let p = resolve_contained_install_file(target_dir, &entry.relative_path)?;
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

    #[test]
    fn installer_refuses_traversal_rooted_and_data_dir_paths() {
        let outer = tempfile::tempdir().expect("outer");
        let dst_dir = outer.path().join("install");
        fs::create_dir_all(dst_dir.join("data")).expect("create data");
        let victim = outer.path().join("victim.txt");
        fs::write(&victim, b"KEEP-ME").expect("write victim");
        let user_data = dst_dir.join("data/user.db");
        fs::write(&user_data, b"USER-DB").expect("write user data");

        // Stage must refuse root-relative, traversal, drive-prefixed, and data/ paths.
        for bad in [
            "/escape.bin",
            "\\escape.bin",
            "../victim.txt",
            "C:escape.bin",
            "data/user.db",
            "DATA/user.db",
            INSTALL_MANIFEST_NAME,
        ] {
            assert!(
                stage_per_user_install(&[(victim.as_path(), bad)], &dst_dir, "0.9.0").is_err(),
                "expected stage rejection for '{bad}'"
            );
        }

        // Tampered manifest with valid SHA-256 pointing at ../victim.txt or data/user.db must
        // fail closed on verify AND uninstall without touching either file.
        for (bad_rel, bytes) in [
            ("../victim.txt", b"KEEP-ME".as_slice()),
            ("data/user.db", b"USER-DB".as_slice()),
        ] {
            let poisoned = InstallManifest {
                schema_version: 1,
                app_name: "Maelstrom".into(),
                version: "0.9.0".into(),
                files: vec![InstallFileEntry {
                    relative_path: bad_rel.into(),
                    sha256_hex: sha256_hex(bytes),
                    size_bytes: bytes.len() as u64,
                }],
            };
            fs::write(
                dst_dir.join(INSTALL_MANIFEST_NAME),
                serde_json::to_string_pretty(&poisoned).unwrap(),
            )
            .unwrap();
            assert!(verify_per_user_install(&dst_dir).is_err(), "{bad_rel}");
            assert!(uninstall_per_user_install(&dst_dir).is_err(), "{bad_rel}");
        }
        assert!(victim.is_file());
        assert!(user_data.is_file());
    }
}
