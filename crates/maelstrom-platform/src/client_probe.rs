//! `client_probe`: Read-only Windows process identity & ASLR module-base probe.
//!
//! Authorized under `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`:
//! reads process PID, image path/SHA-256, and main module base address for an already
//! selected HWND to feed `MemoryMapRegistry::validate_fresh_run` on every fresh attach.
//! Performs zero memory writes, zero packet injection, and zero on-disk modifications.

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

#[cfg(windows)]
impl ClientProcessProbe for WindowsClientProcessProbe {
    fn sample_hwnd(&self, hwnd: u64) -> Option<ClientMemorySample> {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows::core::PWSTR;
        use windows::Win32::Foundation::{CloseHandle, HWND};
        use windows::Win32::System::ProcessStatus::{
            EnumProcessModulesEx, GetModuleInformation, LIST_MODULES_DEFAULT, MODULEINFO,
        };
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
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
        let handle = unsafe {
            OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?
        };

        let mut module_base: u64 = 0;
        let mut image_hash = String::new();
        let mut image_size: u64 = 0;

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
                    image_size = u64::from(mod_info.SizeOfImage);
                }
            }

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
                if let Ok(bytes) = std::fs::read(&path_os) {
                    image_hash = crate::client_preflight::sha256_hex(&bytes);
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

        let observed_blocks = if module_base != 0 {
            vec![
                (
                    "w101.ui_tree_root".to_string(),
                    module_base,
                    image_size & 0xFFFF_FFFF,
                    !image_hash.is_empty(),
                ),
                ("w101.client_pose".to_string(), module_base, 0x10, !image_hash.is_empty()),
            ]
        } else {
            Vec::new()
        };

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

/// Verifies `manifest` and `hwnd` against `rule` using `probe` before any live attach.
/// Fails closed on unpinned `"auto"` fingerprints, missing process samples, or SHA-256 mismatches.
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
    if manifest.game_build_fingerprint.as_deref() != Some(rule.expected_build_fingerprint.as_str()) {
        return Err(format!(
            "manifest game_build_fingerprint {:?} != expected {:?}",
            manifest.game_build_fingerprint, rule.expected_build_fingerprint
        ));
    }
    let sample = probe
        .sample_hwnd(hwnd)
        .ok_or_else(|| format!("unable to sample target process for HWND 0x{hwnd:X}"))?;
    if sample.process_id == 0 {
        return Err("target process sample returned PID 0".into());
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
}
