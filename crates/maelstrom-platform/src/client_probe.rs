//! `client_probe`: Read-only Windows process identity & ASLR module-base probe.
//!
//! Authorized under `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`:
//! reads process PID, image path/SHA-256, and main module base address for an already
//! selected HWND to feed `MemoryMapRegistry::validate_fresh_run` on every fresh attach. It
//! reports no memory blocks: block readability comes from the pack's memory profile.
//! Performs zero memory writes, zero packet injection, and zero on-disk modifications.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.client.identity-probe",
        inputs: &["pid", "pinned-digest"],
        outputs: &["process-identity", "module-base"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::maelstrom_vm::ClientMemorySample;

/// Trait abstracting read-only client memory identity & module base inspection.
pub trait ClientProcessProbe: Send + Sync {
    fn sample_hwnd(&self, hwnd: u64) -> Option<ClientMemorySample>;
}

/// Deterministic offline probe for replay, CI, and non-Windows hosts.
#[derive(Debug, Clone)]
pub struct MockClientProcessProbe {
    pub sample: ClientMemorySample,
}

impl Default for MockClientProcessProbe {
    fn default() -> Self {
        Self {
            sample: ClientMemorySample {
                process_id: 0,
                image_hash: String::new(),
                module_base: 0,
                observed_blocks: Vec::new(),
            },
        }
    }
}

impl ClientProcessProbe for MockClientProcessProbe {
    fn sample_hwnd(&self, _hwnd: u64) -> Option<ClientMemorySample> {
        Some(self.sample.clone())
    }
}

#[cfg(windows)]
pub struct WindowsClientProcessProbe;

/// Maximum cached `(pid, process_creation_filetime, path, size, last_write_time) -> sha256_hex`
/// entries retained in [`EXE_DIGEST_CACHE`] so repeated 60 Hz liveness/dispatch checks avoid
/// re-reading 40–120 MiB game executables from disk while bounding memory strictly.
const MAX_EXE_DIGEST_CACHE_ENTRIES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedExeDigestKey {
    pid: u32,
    process_creation_ft: u64,
    path: std::ffi::OsString,
    file_size: u64,
    file_last_write_time: u64,
}

static EXE_DIGEST_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::VecDeque<(CachedExeDigestKey, String)>>,
> = std::sync::OnceLock::new();

fn resolve_cached_or_compute_exe_sha256(
    key: CachedExeDigestKey,
    compute: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let cache =
        EXE_DIGEST_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((_, digest)) = guard.iter().find(|(k, _)| *k == key) {
            return Some(digest.clone());
        }
    }
    let computed = compute()?;
    if computed.is_empty() {
        return None;
    }
    if let Ok(mut guard) = cache.lock() {
        if !guard.iter().any(|(k, _)| *k == key) {
            if guard.len() >= MAX_EXE_DIGEST_CACHE_ENTRIES {
                guard.pop_front();
            }
            guard.push_back((key, computed.clone()));
        }
    }
    Some(computed)
}

#[cfg(windows)]
impl ClientProcessProbe for WindowsClientProcessProbe {
    fn sample_hwnd(&self, hwnd: u64) -> Option<ClientMemorySample> {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use std::os::windows::fs::MetadataExt;
        use windows::core::PWSTR;
        use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND};
        use windows::Win32::System::ProcessStatus::{
            EnumProcessModulesEx, GetModuleInformation, LIST_MODULES_DEFAULT, MODULEINFO,
        };
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
        };
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

        if hwnd == 0 {
            return None;
        }
        let target_hwnd = HWND(hwnd as isize as *mut std::ffi::c_void);
        let mut pid: u32 = 0;
        // SAFETY: `pid` is a valid stack out-pointer; `hwnd != 0` was checked above.
        unsafe {
            let _ = GetWindowThreadProcessId(target_hwnd, Some(&mut pid));
        }
        if pid == 0 {
            return None;
        }

        // SAFETY: Read-only process handle (`PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`); closed below.
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()? };

        let mut module_base: u64 = 0;
        let mut image_hash = String::new();

        // SAFETY: `handle` is valid and owned by this function; all out-buffers have exact byte sizes
        // matching their Win32 structs, and `CloseHandle(handle)` runs before returning.
        unsafe {
            let mut hmod = windows::Win32::Foundation::HMODULE::default();
            let mut cb_needed: u32 = 0;
            if EnumProcessModulesEx(
                handle,
                &mut hmod,
                std::mem::size_of::<windows::Win32::Foundation::HMODULE>() as u32,
                &mut cb_needed,
                LIST_MODULES_DEFAULT,
            )
            .is_ok()
            {
                let mut mod_info = MODULEINFO::default();
                if GetModuleInformation(
                    handle,
                    hmod,
                    &mut mod_info,
                    std::mem::size_of::<MODULEINFO>() as u32,
                )
                .is_ok()
                {
                    module_base = mod_info.lpBaseOfDll as usize as u64;
                }
            }

            let mut creation_ft = FILETIME::default();
            let mut exit_ft = FILETIME::default();
            let mut kernel_ft = FILETIME::default();
            let mut user_ft = FILETIME::default();
            let creation_u64 = if GetProcessTimes(
                handle,
                &mut creation_ft,
                &mut exit_ft,
                &mut kernel_ft,
                &mut user_ft,
            )
            .is_ok()
            {
                (u64::from(creation_ft.dwHighDateTime) << 32) | u64::from(creation_ft.dwLowDateTime)
            } else {
                0
            };

            let mut buf = vec![0u16; 512];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok()
            {
                let path_os = OsString::from_wide(&buf[..size as usize]);
                if creation_u64 != 0 {
                    if let Ok(meta) = std::fs::metadata(&path_os) {
                        let key = CachedExeDigestKey {
                            pid,
                            process_creation_ft: creation_u64,
                            path: path_os.clone(),
                            file_size: meta.file_size(),
                            file_last_write_time: meta.last_write_time(),
                        };
                        if let Some(cached_or_fresh) =
                            resolve_cached_or_compute_exe_sha256(key, || {
                                std::fs::read(&path_os)
                                    .ok()
                                    .map(|bytes| crate::client_preflight::sha256_hex(&bytes))
                            })
                        {
                            image_hash = cached_or_fresh;
                        }
                    }
                }
                if image_hash.is_empty() {
                    if let Ok(bytes) = std::fs::read(&path_os) {
                        image_hash = crate::client_preflight::sha256_hex(&bytes);
                    }
                }
            }

            let _ = CloseHandle(handle);
        }

        // Hashing may outlive the original window. Check the current owner again.
        let mut current_pid = 0;
        // SAFETY: only queries the supplied window and writes to a local PID.
        unsafe { GetWindowThreadProcessId(target_hwnd, Some(&mut current_pid)) };
        if current_pid != pid {
            return None;
        }

        // No block observations. This probe reads process identity only; it does not know any
        // game's memory layout, and it used to report fixed W101 blocks (`w101.client_pose` at
        // module base + 0x10) as readable whenever a hash existed. Those were placeholders, not
        // measured addresses, so the data server advertised a pose read that did not exist.
        // Readable memory comes from the pack's memory profile and its admission, never here.
        let observed_blocks = Vec::new();

        Some(ClientMemorySample {
            process_id: pid,
            image_hash,
            module_base,
            observed_blocks,
        })
    }
}

#[cfg(not(windows))]
pub struct WindowsClientProcessProbe;

#[cfg(not(windows))]
impl ClientProcessProbe for WindowsClientProcessProbe {
    fn sample_hwnd(&self, _hwnd: u64) -> Option<ClientMemorySample> {
        None
    }
}

/// Pinned target-identity contract (`PROP-ATTACH-01`) for non-W101 and W101 adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetIdentityRule {
    pub expected_build_fingerprint: String,
    pub expected_image_sha256: Option<String>,
}

/// Image digest constraint extracted from `manifest.game_build_fingerprint` (`ADAPTER-STALE-PIN`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinnedDigestExpectation {
    /// Full 64-character lowercase SHA-256 digest (bare 64-hex or `<edition>-sha256:<64hex>`).
    FullSha256(String),
    /// Legacy 16-character lowercase SHA-256 prefix (`<edition>-sha256:<16hex>`).
    LegacyPrefix16(String),
}

/// Parses an embedded SHA-256 expectation from a pinned `game_build_fingerprint`.
///
/// - Bare 64-hex -> `FullSha256`
/// - `<edition>-sha256:<64hex>` or `sha256:<64hex>` -> `FullSha256`
/// - Legacy `<edition>-sha256:<16hex>` or `sha256:<16hex>` -> `LegacyPrefix16`
/// - Any malformed `sha256:<invalid>` suffix -> `Err` (fail closed)
/// - Plain non-hash edition label (e.g. `"mc-1.21.4"`) -> `Ok(None)`
pub fn parse_pinned_image_digest(
    fingerprint: &str,
) -> Result<Option<PinnedDigestExpectation>, String> {
    let trimmed = fingerprint.trim();
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(Some(PinnedDigestExpectation::FullSha256(
            trimmed.to_ascii_lowercase(),
        )));
    }
    let lower = trimmed.to_ascii_lowercase();
    let suffix = if let Some(rest) = lower.strip_prefix("sha256:") {
        Some(rest)
    } else if let Some((_, rest)) = lower.rsplit_once("-sha256:") {
        Some(rest)
    } else if let Some((_, rest)) = lower.rsplit_once("sha256:") {
        Some(rest)
    } else {
        None
    };
    let Some(hex_digest) = suffix else {
        return Ok(None);
    };
    let hex_digest = hex_digest.trim();
    let is_hex = hex_digest.bytes().all(|b| b.is_ascii_hexdigit());
    if is_hex && hex_digest.len() == 64 {
        Ok(Some(PinnedDigestExpectation::FullSha256(
            hex_digest.to_string(),
        )))
    } else if is_hex && hex_digest.len() == 16 {
        Ok(Some(PinnedDigestExpectation::LegacyPrefix16(
            hex_digest.to_string(),
        )))
    } else {
        Err(format!(
            "malformed sha256 pin in game_build_fingerprint '{trimmed}'; re-pin with a 64-hex SHA-256 digest"
        ))
    }
}

/// Verifies `manifest` and `hwnd` against `rule` using `probe` before any live attach.
/// Fails closed on unpinned `"auto"` fingerprints, missing process samples, manifest-pinned
/// digest mismatches (full 64-hex or legacy 16-hex prefix), malformed `sha256:` pins, or
/// explicit caller `expected_image_sha256` mismatches (`ADAPTER-STALE-PIN`).
pub fn verify_target_identity(
    probe: &dyn ClientProcessProbe,
    hwnd: u64,
    manifest: &maelstrom_core::adapter_manifest::AdapterManifest,
    rule: &TargetIdentityRule,
) -> Result<ClientMemorySample, String> {
    if hwnd == 0 {
        return Err("target identity check requires a non-zero HWND".into());
    }
    manifest.validate_live_qualification_ready()?;
    if manifest.game_build_fingerprint.as_deref() != Some(rule.expected_build_fingerprint.as_str())
    {
        return Err(format!(
            "manifest game_build_fingerprint {:?} != expected {:?}",
            manifest.game_build_fingerprint, rule.expected_build_fingerprint
        ));
    }
    let pinned_digest = match manifest.game_build_fingerprint.as_deref() {
        Some(fp) => parse_pinned_image_digest(fp)?,
        None => None,
    };
    let sample = probe
        .sample_hwnd(hwnd)
        .ok_or_else(|| format!("unable to sample target process for HWND 0x{hwnd:X}"))?;
    if sample.process_id == 0 {
        return Err("target process sample returned PID 0".into());
    }
    match pinned_digest {
        Some(PinnedDigestExpectation::FullSha256(expected_sha)) => {
            if sample.image_hash.is_empty()
                || !sample.image_hash.eq_ignore_ascii_case(&expected_sha)
            {
                return Err(format!(
                    "image SHA-256 '{}' != manifest pinned '{}'",
                    sample.image_hash, expected_sha
                ));
            }
        }
        Some(PinnedDigestExpectation::LegacyPrefix16(prefix)) => {
            let sampled_is_full_hex = sample.image_hash.len() == 64
                && sample.image_hash.bytes().all(|b| b.is_ascii_hexdigit());
            if !sampled_is_full_hex || !sample.image_hash[..16].eq_ignore_ascii_case(&prefix) {
                return Err(format!(
                    "image SHA-256 '{}' != manifest legacy 16-hex pin '{}' (re-pin with full 64-hex SHA-256)",
                    sample.image_hash, prefix
                ));
            }
        }
        None => {}
    }
    if let Some(expected_sha) = &rule.expected_image_sha256 {
        if !sample.image_hash.eq_ignore_ascii_case(expected_sha) {
            return Err(format!(
                "image SHA-256 '{}' != expected '{}'",
                sample.image_hash, expected_sha
            ));
        }
    }
    Ok(sample)
}

/// Qualifies an observation against both the active binding and any caller-supplied owner.
pub(crate) fn check_window_owner(
    hwnd: u64,
    sampled_pid: u32,
    previous: Option<(u64, u32)>,
    expected_pid: Option<u64>,
) -> Result<(), String> {
    if previous.is_some_and(|(handle, pid)| handle == hwnd && pid != sampled_pid) {
        return Err("window owner changed; disconnect before rebinding".into());
    }
    if expected_pid.is_some_and(|pid| pid != u64::from(sampled_pid)) {
        return Err("window owner differs from expected_pid".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a real attach now feeds the data server: process identity, no invented blocks. The
    /// W101 pose must not appear as an active memory block, since no measured binding backs it.
    #[cfg(feature = "w101-builtin")]
    #[test]
    fn an_identity_only_sample_advertises_no_w101_memory_block() {
        let mut srv = crate::data_server::MaelstromDataServer::new_w101_default("");
        let sample = ClientMemorySample {
            process_id: 4242,
            image_hash: "10cf5895".into(),
            module_base: 0x7FF6_8662_0000,
            observed_blocks: Vec::new(),
        };
        srv.validate_fresh_run(0.0, &sample);
        let manifest = srv.memory_registry.manifest();
        let active: Vec<&str> = manifest
            .active_blocks
            .iter()
            .map(|b| b.block_id.as_str())
            .collect();
        assert!(!active.contains(&"w101.client_pose"), "{active:?}");
        assert!(!active.contains(&"w101.ui_tree_root"), "{active:?}");
    }

    #[test]
    fn recycled_hwnd_requires_rebinding_even_for_identical_executables() {
        let binding = Some((42, 100));
        assert!(check_window_owner(42, 100, binding, None).is_ok());
        assert!(check_window_owner(42, 200, binding, None).is_err());
        assert!(check_window_owner(42, 200, binding, Some(200)).is_err());
        assert!(check_window_owner(43, 200, binding, Some(100)).is_err());
        assert!(check_window_owner(42, 200, None, Some(200)).is_ok());
    }

    #[test]
    fn verify_target_identity_rejects_auto_fingerprint_and_sha_mismatch() {
        let probe = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 4242,
                image_hash: "deadbeef".into(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };
        let auto_manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"auto"}"#,
        )
        .unwrap();
        let rule = TargetIdentityRule {
            expected_build_fingerprint: "mc-1.21.4".into(),
            expected_image_sha256: Some("deadbeef".into()),
        };
        assert!(verify_target_identity(&probe, 0x1001, &auto_manifest, &rule).is_err());

        let pinned_manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"mc-1.21.4"}"#,
        )
        .unwrap();
        let ok = verify_target_identity(&probe, 0x1001, &pinned_manifest, &rule).expect("valid");
        assert_eq!(ok.process_id, 4242);

        let bad_sha = TargetIdentityRule {
            expected_build_fingerprint: "mc-1.21.4".into(),
            expected_image_sha256: Some("cafebabe".into()),
        };
        assert!(verify_target_identity(&probe, 0x1001, &pinned_manifest, &bad_sha).is_err());
    }

    #[test]
    fn producer_pinned_manifest_rejects_mismatched_binary_without_caller_override() {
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

        let dir = tempfile::tempdir().expect("tempdir");
        let bin_a = dir.path().join("client_a.exe");
        let bin_b = dir.path().join("client_b.exe");
        let bytes_a = synthetic_pe(b"\x90\x90\xC3");
        let bytes_b = synthetic_pe(b"\x90\xCC\xC3");
        std::fs::write(&bin_a, &bytes_a).expect("write a");
        std::fs::write(&bin_b, &bytes_b).expect("write b");
        let sha_a = crate::client_preflight::sha256_hex(&bytes_a);
        let sha_b = crate::client_preflight::sha256_hex(&bytes_b);
        assert_ne!(sha_a, sha_b);

        // 1. Producer emits full 64-hex `<edition>-sha256:<64hex>` in updated manifest.
        let (pinned, produced_sha, updated_json) =
            crate::client_preflight::pin_manifest_from_executable(
                r#"{"schema_version":1,"game_id":"fixture","pack_revision":"1.0.0","game_build_fingerprint":"auto"}"#,
                &bin_a,
                "fixture-1.0",
            )
            .expect("pin a");
        assert_eq!(produced_sha, sha_a);
        assert_eq!(pinned, format!("fixture-1.0-sha256:{sha_a}"));
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(&updated_json)
            .expect("parse updated manifest");

        let probe_a = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 1001,
                image_hash: sha_a.clone(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };
        let probe_b = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 1002,
                image_hash: sha_b.clone(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };

        // Feed producer output directly into verify_target_identity with NO caller override!
        let rule_no_override = TargetIdentityRule {
            expected_build_fingerprint: pinned.clone(),
            expected_image_sha256: None,
        };
        assert!(verify_target_identity(&probe_a, 0x2001, &manifest, &rule_no_override).is_ok());
        let err_b = verify_target_identity(&probe_b, 0x2002, &manifest, &rule_no_override)
            .expect_err("stale pin must reject mismatched binary without caller override");
        assert!(err_b.contains("manifest pinned"), "{err_b}");

        // 2. Legacy 16-hex `<edition>-sha256:<16hex>` pin also rejects mismatched binary without override.
        let legacy_fp = format!("fixture-1.0-sha256:{}", &sha_a[..16]);
        let mut legacy_manifest = manifest.clone();
        legacy_manifest.game_build_fingerprint = Some(legacy_fp.clone());
        let legacy_rule = TargetIdentityRule {
            expected_build_fingerprint: legacy_fp,
            expected_image_sha256: None,
        };
        assert!(verify_target_identity(&probe_a, 0x2001, &legacy_manifest, &legacy_rule).is_ok());
        let legacy_err = verify_target_identity(&probe_b, 0x2002, &legacy_manifest, &legacy_rule)
            .expect_err("legacy 16-hex pin must reject mismatched binary");
        assert!(legacy_err.contains("legacy 16-hex pin"), "{legacy_err}");

        // 3. Bare 64-hex pin enforces full digest without caller override.
        let mut bare_manifest = manifest.clone();
        bare_manifest.game_build_fingerprint = Some(sha_a.clone());
        let bare_rule = TargetIdentityRule {
            expected_build_fingerprint: sha_a,
            expected_image_sha256: None,
        };
        assert!(verify_target_identity(&probe_a, 0x2001, &bare_manifest, &bare_rule).is_ok());
        assert!(verify_target_identity(&probe_b, 0x2002, &bare_manifest, &bare_rule).is_err());

        // 4. Malformed `sha256:` pin fails closed even if binary exists.
        let mut bad_manifest = manifest;
        bad_manifest.game_build_fingerprint = Some("fixture-1.0-sha256:1234".into());
        let bad_rule = TargetIdentityRule {
            expected_build_fingerprint: "fixture-1.0-sha256:1234".into(),
            expected_image_sha256: None,
        };
        assert!(verify_target_identity(&probe_a, 0x2001, &bad_manifest, &bad_rule).is_err());
    }

    #[test]
    fn exe_digest_cache_hits_on_matching_process_and_invalidates_on_recycle_or_patch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = AtomicUsize::new(0);
        let base_key = CachedExeDigestKey {
            pid: 4242,
            process_creation_ft: 133_700_000_000,
            path: std::ffi::OsString::from("F:\\Mock\\Game.exe"),
            file_size: 88_000_000,
            file_last_write_time: 99_000_111,
        };

        let first = resolve_cached_or_compute_exe_sha256(base_key.clone(), || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some("aaaa".repeat(16))
        });
        assert_eq!(first.as_deref(), Some("aaaa".repeat(16).as_str()));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Exact match -> zero recomputation.
        let second = resolve_cached_or_compute_exe_sha256(base_key.clone(), || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some("bbbb".repeat(16))
        });
        assert_eq!(second, first);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Recycled PID (different creation FILETIME) -> forces fresh SHA-256 read.
        let mut recycled = base_key.clone();
        recycled.process_creation_ft += 1;
        let third = resolve_cached_or_compute_exe_sha256(recycled, || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some("cccc".repeat(16))
        });
        assert_eq!(third.as_deref(), Some("cccc".repeat(16).as_str()));
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Patched file on disk (different write time) -> forces fresh SHA-256 read.
        let mut patched = base_key;
        patched.file_last_write_time += 10;
        let fourth = resolve_cached_or_compute_exe_sha256(patched, || {
            calls.fetch_add(1, Ordering::SeqCst);
            Some("dddd".repeat(16))
        });
        assert_eq!(fourth.as_deref(), Some("dddd".repeat(16).as_str()));
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }
}
