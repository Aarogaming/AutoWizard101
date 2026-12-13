//! `fixture_integrity`: Read-only offline fixture manifest verifier.
//!
//! Replaced `tools/check_fixture_integrity.py`. Verifies every file listed in an
//! `autowizard101-offline-observer-fixtures` v1 manifest without loading game tools:
//! - Enforces a `1 MiB` manifest size cap, strict unique JSON keys (rejecting duplicate keys
//!   anywhere in the manifest), `fixtureSetVersion == 1`, and `1..=10_000` bounded entries.
//! - Rejects absolute paths, `..`/`.` segments, backslashes, colons, unnormalized slashes,
//!   symlink/junction escapes outside the manifest directory, self-references, and duplicate
//!   canonical targets.
//! - Verifies exact byte length (`<= 64 MiB`) and lowercase 64-hex SHA-256 digest per file.
//!
//! Hashes detect changed bytes, not authenticity or successful gameplay.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.fixtures.verify",
        inputs: &["manifest-file"],
        outputs: &["integrity-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::Serialize;

/// Maximum manifest file size (`1 MiB`): a file list, never fixture content.
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// Maximum individual fixture file size (`64 MiB`), which bounds the memory one entry can take.
pub const MAX_FIXTURE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum number of entries allowed in one fixture manifest.
pub const MAX_MANIFEST_FILES: usize = 10_000;

/// Structured report emitted by [`verify_fixture_manifest`] (`maelstrom.fixture-integrity.v1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FixtureIntegrityReport {
    pub kind: String,
    pub passed: bool,
    pub checked: usize,
    pub expected: usize,
    pub errors: Vec<String>,
}

/// Wrapper preserving insertion order while rejecting duplicate JSON object keys at any nesting
/// depth, so a repeated file name cannot silently drop an entry.
#[derive(Debug, Clone)]
enum UniqueJson {
    Other,
    Int(i64),
    Uint(u64),
    Str(String),
    Object(Vec<(String, UniqueJson)>),
}

impl UniqueJson {
    fn as_object(&self) -> Option<&[(String, UniqueJson)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&UniqueJson> {
        self.as_object()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_strict_u64(&self) -> Option<u64> {
        match self {
            Self::Uint(n) => Some(*n),
            Self::Int(n) if *n >= 0 => Some(*n as u64),
            _ => None,
        }
    }
}

struct UniqueJsonVisitor;

impl<'de> Visitor<'de> for UniqueJsonVisitor {
    type Value = UniqueJson;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value with unique object keys")
    }

    fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
        Ok(UniqueJson::Other)
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(UniqueJson::Int(v))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(UniqueJson::Uint(v))
    }

    fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
        Ok(UniqueJson::Other)
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(UniqueJson::Str(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(UniqueJson::Str(v))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueJson::Other)
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element_seed(UniqueJsonSeed)?.is_some() {}
        Ok(UniqueJson::Other)
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut out: Vec<(String, UniqueJson)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom(format!("Duplicate manifest key: {key}")));
            }
            let val = map.next_value_seed(UniqueJsonSeed)?;
            out.push((key, val));
        }
        Ok(UniqueJson::Object(out))
    }
}

struct UniqueJsonSeed;

impl<'de> de::DeserializeSeed<'de> for UniqueJsonSeed {
    type Value = UniqueJson;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueJsonVisitor)
    }
}

fn parse_unique_json(text: &str) -> Result<UniqueJson, String> {
    let mut de = serde_json::Deserializer::from_str(text);
    let val = de::DeserializeSeed::deserialize(UniqueJsonSeed, &mut de)
        .map_err(|e| format!("invalid manifest JSON: {e}"))?;
    de.end()
        .map_err(|e| format!("trailing manifest JSON data: {e}"))?;
    Ok(val)
}

fn is_valid_relative_posix_path(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('/')
        || name.ends_with('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
    {
        return false;
    }
    let mut parts = Vec::new();
    for seg in name.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return false;
        }
        parts.push(seg);
    }
    !parts.is_empty() && parts.join("/") == name
}

fn is_lower_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn verify_one_entry(
    root: &Path,
    manifest: &Path,
    identities: &mut BTreeSet<PathBuf>,
    name: &str,
    expected: &UniqueJson,
) -> Result<(), String> {
    if !is_valid_relative_posix_path(name) {
        return Err("invalid relative path".to_string());
    }
    let candidate = root.join(name);
    let resolved = fs::canonicalize(&candidate).map_err(|e| format!("{e}"))?;
    // Canonicalize before reading so a symlink or junction cannot escape the fixture pack.
    if !resolved.starts_with(root) || resolved == manifest || !resolved.is_file() {
        return Err("not a contained fixture file".to_string());
    }
    if !identities.insert(resolved.clone()) {
        return Err("duplicate resolved fixture path".to_string());
    }
    let Some(expected_bytes) = expected.get("bytes").and_then(UniqueJson::as_strict_u64) else {
        return Err("invalid size or SHA-256".to_string());
    };
    if expected_bytes > MAX_FIXTURE_FILE_BYTES {
        return Err("invalid size or SHA-256".to_string());
    }
    let Some(expected_sha) = expected
        .get("sha256")
        .and_then(UniqueJson::as_str)
        .filter(|s| is_lower_sha256_hex(s))
    else {
        return Err("invalid size or SHA-256".to_string());
    };

    let file = fs::File::open(&resolved).map_err(|e| format!("{e}"))?;
    let mut buf = Vec::new();
    file.take(expected_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("{e}"))?;
    if buf.len() as u64 > expected_bytes {
        return Err("size mismatch".to_string());
    }
    if buf.len() as u64 != expected_bytes {
        return Err("size or digest mismatch".to_string());
    }
    let actual_sha = maelstrom_core::virtual_patch::sha256_hex(&buf);
    if actual_sha != expected_sha {
        return Err("size or digest mismatch".to_string());
    }
    Ok(())
}

/// The manifest path from a command line that is exactly `--verify-fixture-manifest <MANIFEST>`.
/// Anything extra is refused: a pass must not look as if it covered an ignored second manifest.
pub fn sole_manifest_argument(args: &[String]) -> Result<&Path, String> {
    match args {
        [flag, manifest] if flag == "--verify-fixture-manifest" => Ok(Path::new(manifest)),
        _ => Err(String::from(
            "usage: --verify-fixture-manifest <MANIFEST>, with nothing else",
        )),
    }
}

/// Verifies every file entry in an `autowizard101-offline-observer-fixtures` v1 manifest.
///
/// Returns `Err(reason)` for manifest-level structural/I/O failures (unreadable, oversized,
/// duplicate JSON keys, wrong version/kind, empty or oversized file map) and `Ok(report)` with
/// `report.passed` indicating whether all per-file checks succeeded.
pub fn verify_fixture_manifest(manifest_path: &Path) -> Result<FixtureIntegrityReport, String> {
    let manifest = fs::canonicalize(manifest_path)
        .map_err(|e| format!("manifest unavailable {}: {e}", manifest_path.display()))?;
    let root = manifest
        .parent()
        .ok_or_else(|| "manifest has no parent directory".to_string())?;

    let mut raw = Vec::new();
    fs::File::open(&manifest)
        .map_err(|e| format!("open {}: {e}", manifest.display()))?
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|e| format!("read {}: {e}", manifest.display()))?;
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err("Fixture manifest exceeds 1 MiB.".to_string());
    }
    let text = String::from_utf8(raw).map_err(|e| format!("manifest is not valid UTF-8: {e}"))?;
    let data = parse_unique_json(&text)?;

    let version_ok = data
        .get("fixtureSetVersion")
        .and_then(UniqueJson::as_strict_u64)
        == Some(1);
    let kind_ok = data.get("kind").and_then(UniqueJson::as_str)
        == Some("autowizard101-offline-observer-fixtures");
    if !version_ok || !kind_ok {
        return Err("Unsupported fixture manifest.".to_string());
    }
    let Some(files) = data.get("files").and_then(UniqueJson::as_object) else {
        return Err("Manifest needs a nonempty bounded file map.".to_string());
    };
    if files.is_empty() || files.len() > MAX_MANIFEST_FILES {
        return Err("Manifest needs a nonempty bounded file map.".to_string());
    }

    let mut errors = Vec::new();
    let mut checked = 0usize;
    let mut identities: BTreeSet<PathBuf> = BTreeSet::new();
    for (name, expected) in files {
        match verify_one_entry(root, &manifest, &mut identities, name, expected) {
            Ok(()) => checked += 1,
            Err(err) => errors.push(format!("{name}: {err}")),
        }
    }

    Ok(FixtureIntegrityReport {
        kind: String::from("maelstrom.fixture-integrity.v1"),
        passed: errors.is_empty(),
        checked,
        expected: files.len(),
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_valid_fixture_manifest_and_rejects_tampering_traversal_and_duplicate_keys() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let payload = b"fixture-frame-bytes-v1";
        let sha = maelstrom_core::virtual_patch::sha256_hex(payload);
        let sub = tmp.path().join("frames");
        fs::create_dir_all(&sub).expect("mkdir");
        fs::write(sub.join("sample.bin"), payload).expect("write fixture");

        let manifest_path = tmp.path().join("manifest.json");
        let write_manifest = |raw: &str| fs::write(&manifest_path, raw).expect("write manifest");

        // 1. Valid manifest passes with checked == expected == 1.
        write_manifest(&format!(
            r#"{{
                "fixtureSetVersion": 1,
                "kind": "autowizard101-offline-observer-fixtures",
                "files": {{
                    "frames/sample.bin": {{ "bytes": {}, "sha256": "{sha}" }}
                }}
            }}"#,
            payload.len()
        ));
        let ok = verify_fixture_manifest(&manifest_path).expect("valid manifest");
        assert!(ok.passed, "{ok:?}");
        assert_eq!(ok.kind, "maelstrom.fixture-integrity.v1");
        assert_eq!(ok.checked, 1);
        assert_eq!(ok.expected, 1);
        assert!(ok.errors.is_empty());

        // 2. Tampered digest fails per-file check cleanly.
        let bad_sha = "0".repeat(64);
        write_manifest(&format!(
            r#"{{
                "fixtureSetVersion": 1,
                "kind": "autowizard101-offline-observer-fixtures",
                "files": {{
                    "frames/sample.bin": {{ "bytes": {}, "sha256": "{bad_sha}" }}
                }}
            }}"#,
            payload.len()
        ));
        let tampered = verify_fixture_manifest(&manifest_path).expect("tampered report");
        assert!(!tampered.passed);
        assert_eq!(tampered.checked, 0);
        assert_eq!(tampered.errors.len(), 1);
        assert!(tampered.errors[0].contains("size or digest mismatch"));

        // 3. Path traversal and self-reference are rejected for the stated reason (the second
        // test covers escapes through links with a real file behind them).
        write_manifest(&format!(
            r#"{{
                "fixtureSetVersion": 1,
                "kind": "autowizard101-offline-observer-fixtures",
                "files": {{
                    "frames/../frames/sample.bin": {{ "bytes": {}, "sha256": "{sha}" }},
                    "manifest.json": {{ "bytes": 1, "sha256": "{sha}" }}
                }}
            }}"#,
            payload.len()
        ));
        let traversal = verify_fixture_manifest(&manifest_path).expect("traversal report");
        assert_eq!(
            traversal.errors,
            [
                "frames/../frames/sample.bin: invalid relative path",
                "manifest.json: not a contained fixture file",
            ]
        );

        // 4. Duplicate JSON keys fail closed at manifest parse time.
        write_manifest(&format!(
            r#"{{
                "fixtureSetVersion": 1,
                "kind": "autowizard101-offline-observer-fixtures",
                "files": {{
                    "frames/sample.bin": {{ "bytes": {}, "sha256": "{sha}" }},
                    "frames/sample.bin": {{ "bytes": {}, "sha256": "{sha}" }}
                }}
            }}"#,
            payload.len(),
            payload.len()
        ));
        let dup = verify_fixture_manifest(&manifest_path).expect_err("duplicate keys must fail");
        assert!(dup.contains("Duplicate manifest key"), "{dup}");

        // 5. Boolean fixtureSetVersion (`true`) or wrong kind fails closed.
        write_manifest(&format!(
            r#"{{
                "fixtureSetVersion": true,
                "kind": "autowizard101-offline-observer-fixtures",
                "files": {{
                    "frames/sample.bin": {{ "bytes": {}, "sha256": "{sha}" }}
                }}
            }}"#,
            payload.len()
        ));
        assert!(verify_fixture_manifest(&manifest_path).is_err());
    }

    #[test]
    fn real_files_outside_the_pack_or_listed_twice_are_rejected() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let payload = b"frame";
        let sha = maelstrom_core::virtual_patch::sha256_hex(payload);
        let (pack, outside) = (tmp.path().join("pack"), tmp.path().join("outside"));
        for dir in [&pack, &outside] {
            fs::create_dir_all(dir).expect("mkdir");
            fs::write(dir.join("frame.bin"), payload).expect("write fixture");
        }
        let away = pack.join("away");
        #[cfg(windows)]
        {
            // A junction needs no privilege, unlike a symbolic link.
            let done = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&away)
                .arg(&outside)
                .output()
                .expect("run mklink");
            assert!(done.status.success(), "mklink failed");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &away).expect("symlink");

        let errors = |entries: &[(&str, usize, &str)]| {
            let files: Vec<String> = entries
                .iter()
                .map(|(name, bytes, digest)| {
                    format!(r#""{name}": {{ "bytes": {bytes}, "sha256": "{digest}" }}"#)
                })
                .collect();
            let manifest = pack.join("manifest.json");
            let body = format!(
                r#"{{"fixtureSetVersion": 1, "kind": "autowizard101-offline-observer-fixtures",
                    "files": {{ {} }} }}"#,
                files.join(",")
            );
            fs::write(&manifest, body).expect("write manifest");
            verify_fixture_manifest(&manifest).expect("report").errors
        };
        assert_eq!(
            errors(&[("away/frame.bin", 5, &sha)]),
            ["away/frame.bin: not a contained fixture file"]
        );
        assert_eq!(
            errors(&[("frame.bin", 4, &sha)]),
            ["frame.bin: size mismatch"]
        );
        assert_eq!(
            errors(&[("frame.bin", 6, &sha)]),
            ["frame.bin: size or digest mismatch"]
        );
        assert_eq!(
            errors(&[("frame.bin", 5, "bad")]),
            ["frame.bin: invalid size or SHA-256"]
        );
        assert!(errors(&[("gone.bin", 5, &sha)])[0].starts_with("gone.bin: "));
        for outside_name in ["C:/outside", "/outside"] {
            assert_eq!(
                errors(&[(outside_name, 5, &sha)]),
                [format!("{outside_name}: invalid relative path")]
            );
        }
        // A boolean is not a byte count, and a pack with nothing listed verifies nothing.
        let manifest = pack.join("manifest.json");
        let with_files = |files: &str| {
            let body = format!(
                r#"{{"fixtureSetVersion": 1, "kind": "autowizard101-offline-observer-fixtures",
                    "files": {{ {files} }} }}"#
            );
            fs::write(&manifest, body).expect("write manifest");
            verify_fixture_manifest(&manifest)
        };
        let boolean = with_files(&format!(
            r#""frame.bin": {{ "bytes": true, "sha256": "{sha}" }}"#
        ))
        .expect("report");
        assert_eq!(boolean.errors, ["frame.bin: invalid size or SHA-256"]);
        assert!(with_files("").is_err());
        // Windows file names ignore case, so two spellings are one file.
        #[cfg(windows)]
        assert_eq!(
            errors(&[("FRAME.bin", 5, &sha), ("frame.bin", 5, &sha)]),
            ["frame.bin: duplicate resolved fixture path"]
        );
        let _ = fs::remove_dir(&away);

        let words = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        let sole = words("--verify-fixture-manifest m.json");
        assert_eq!(sole_manifest_argument(&sole), Ok(Path::new("m.json")));
        for bad in [
            "--verify-fixture-manifest",
            "--verify-fixture-manifest m.json other.json",
            "m.json --verify-fixture-manifest",
        ] {
            assert!(sole_manifest_argument(&words(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_checked_in_observer_pack_verifies() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/fixtures/diego_observer/v1/manifest.json");
        let report = verify_fixture_manifest(&manifest).expect("report");
        assert!(report.passed, "{:?}", report.errors);
        assert_eq!((report.checked, report.expected), (23, 23));
    }
}
