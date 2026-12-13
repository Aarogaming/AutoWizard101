#![deny(missing_docs)]
//! `onboard_attach`: Platform execution coordinator for `AttachPacket` (`PROP-ONBOARD-ATTACH-01`).
//!
//! Composes existing `AdapterManifest`, `parse_hud_calib_rois`, `WindowsClientProcessProbe`,
//! `skeleton_autofill`, `OsGameInputLease`, and `audit_chain` primitives without creating a
//! second host, lease, or recorder. Window discovery matches strictly against enumerated
//! executable basenames (`QueryFullProcessImageNameW`), never raw window-title guessing.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.onboard.attach",
        inputs: &["attach-packet", "windows"],
        outputs: &["attach-report"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use std::fs;
use std::path::Path;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::onboard_packet::{
    AttachPacket, OnboardRunProfile, OnboardSessionReport, OnboardTerminalDisposition,
};
use maelstrom_core::skeleton_autofill::{
    build_autofill_patch_from_json, stage_autofill_as_virtual_patch_set,
};

use crate::adapter_sensors::parse_hud_calib_rois;
use crate::calibration::calibrate_window_geometry;
use crate::client_probe::{verify_target_identity, ClientProcessProbe, TargetIdentityRule};
use crate::knowledge_db::build_knowledge_revision_index;

/// Enumerates visible top-level windows whose owning process executable basename matches
/// `expected_exe_basename` case-insensitively (e.g. `"WizardGraphicalClient.exe"`).
///
/// Never matches by window title so browser tabs or spoofed captions cannot hijack attach.
#[cfg(windows)]
#[must_use]
pub fn enumerate_windows_by_process_image(expected_exe_basename: &str) -> Vec<(u64, u32)> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct EnumCtx {
        target_lower: String,
        matches: Vec<(u64, u32)>,
    }

    // SAFETY: Invoked synchronously by Win32 `EnumWindows` with `lparam` pointing to `EnumCtx`.
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to the stack-allocated `EnumCtx` for the synchronous duration
        // of `EnumWindows`. All Win32 handles opened inside this callback are closed before return.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let ctx = &mut *(lparam.0 as *mut EnumCtx);
            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return BOOL(1);
            }
            if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buf = [0u16; 512];
                let mut size = buf.len() as u32;
                if QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_FORMAT(0),
                    PWSTR(buf.as_mut_ptr()),
                    &mut size,
                )
                .is_ok()
                {
                    let os_str = OsString::from_wide(&buf[..size as usize]);
                    if let Some(base) = Path::new(&os_str).file_name().and_then(|n| n.to_str()) {
                        if base.eq_ignore_ascii_case(&ctx.target_lower) {
                            ctx.matches.push((hwnd.0 as usize as u64, pid));
                        }
                    }
                }
                let _ = CloseHandle(handle);
            }
            BOOL(1)
        }
    }

    let trimmed = expected_exe_basename.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut ctx = EnumCtx {
        target_lower: trimmed.to_ascii_lowercase(),
        matches: Vec::new(),
    };
    // SAFETY: `enum_proc` is a valid `WNDENUMPROC` and `&mut ctx` outlives `EnumWindows`.
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));
    }
    ctx.matches
}

/// Non-Windows stub returning an empty window list cleanly in offline CI.
#[cfg(not(windows))]
#[must_use]
pub fn enumerate_windows_by_process_image(_expected_exe_basename: &str) -> Vec<(u64, u32)> {
    Vec::new()
}

/// Evaluates an [`AttachPacket`] against `games_dir/<slug>/` (`manifest.json` + optional
/// `hud-calib.json`), target probe, and optional `demo_trace_json` / `knowledge_db_path`.
///
/// Fails closed into [`OnboardTerminalDisposition::HardBlock`] whenever:
/// - `packet.validate()` fails,
/// - `manifest.json` is missing or invalid,
/// - `mode == Play` without `lease_held == true` or without a pinned `game_build_fingerprint`,
/// - `profile == PromotionWave` without a pinned `game_build_fingerprint`,
/// - `profile == GuardedImpl` without a resolved `HWND`,
/// - `mode == Play` against a window whose client area is under 800x600 or unreadable, or
/// - `expected_build_fingerprint` / `expected_image_sha256` fails `verify_target_identity`.
pub fn evaluate_attach_packet(
    games_dir: Option<&Path>,
    packet: &AttachPacket,
    lease_held: bool,
    probe: &dyn ClientProcessProbe,
    demo_trace_json: Option<&str>,
    knowledge_db_path: Option<&Path>,
    in_progress: bool,
) -> OnboardSessionReport {
    let make_hard_block = |reason: String| OnboardSessionReport {
        slug: packet.slug.clone(),
        mode: packet.mode,
        profile: packet.profile,
        disposition: OnboardTerminalDisposition::HardBlock,
        resolved_hwnd: packet.hwnd,
        resolved_pid: None,
        build_fingerprint: None,
        live_ready: false,
        wgc_capture_opened: false,
        hud_roi_count: 0,
        sensor_health_count: 0,
        candidate_bindings: 0,
        unbound_entities: Vec::new(),
        autofill_patch_set_digest: None,
        repeated_sequences: Vec::new(),
        cleanup_verified: !lease_held,
        audit_tip_hash: None,
        block_reason: Some(reason),
    };

    if let Err(err) = packet.validate() {
        return make_hard_block(err);
    }
    let Some(gdir) = games_dir else {
        return make_hard_block("games_dir not configured".to_string());
    };
    let ws_dir = gdir.join(&packet.slug);
    let manifest_path = ws_dir.join("manifest.json");
    let manifest_raw = match fs::read_to_string(&manifest_path) {
        Ok(s) => s,
        Err(_) => return make_hard_block(format!("manifest.json not found for '{}'", packet.slug)),
    };
    let manifest = match AdapterManifest::from_json(&manifest_raw) {
        Ok(m) => m,
        Err(e) => return make_hard_block(format!("invalid manifest.json: {e:?}")),
    };

    let live_ready = manifest.validate_live_qualification_ready().is_ok();
    if packet.mode.actuates() {
        if !lease_held {
            return make_hard_block(
                "Play and Calibrate modes require an active single-owner OsGameInputLease"
                    .to_string(),
            );
        }
        if !live_ready {
            return make_hard_block(
                "Play and Calibrate modes require a pinned game_build_fingerprint (cannot be 'auto')".to_string(),
            );
        }
    }
    if packet.profile == OnboardRunProfile::PromotionWave && !live_ready {
        return make_hard_block(
            "promotion_wave profile requires a pinned game_build_fingerprint".to_string(),
        );
    }

    // Resolve target window: explicit HWND first, else single match by executable basename.
    let (resolved_hwnd, mut resolved_pid) = if let Some(h) = packet.hwnd {
        (Some(h), None)
    } else if let Some(ref exe_name) = packet.process_name {
        let candidates = enumerate_windows_by_process_image(exe_name);
        if candidates.len() > 1 {
            return make_hard_block(format!(
                "ambiguous process_name '{exe_name}' matched {} visible windows; pass explicit hwnd",
                candidates.len()
            ));
        }
        match candidates.first().copied() {
            Some((h, pid)) => (Some(h), Some(pid)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    if packet.profile == OnboardRunProfile::GuardedImpl && resolved_hwnd.is_none() {
        return make_hard_block("guarded_impl profile requires a resolved target HWND".to_string());
    }

    // With no window nothing below can check identity, so neither Play nor a caller's identity
    // expectation may pass.
    if resolved_hwnd.is_none() {
        if packet.mode.actuates() {
            return make_hard_block(
                "Play and Calibrate modes require a resolved target HWND".to_string(),
            );
        }
        if packet.expected_build_fingerprint.is_some() || packet.expected_image_sha256.is_some() {
            return make_hard_block(
                "identity expectation supplied but no target window resolved to check it"
                    .to_string(),
            );
        }
    }

    if let Some(hwnd) = resolved_hwnd {
        if packet.mode.actuates() {
            let edge = crate::win_edge_guards::inspect_window_edge_guards(hwnd);
            if edge.uipi_blocked {
                return make_hard_block(
                    "UIPI privilege mismatch: target window is elevated (Administrator) while Maelstrom is running un-elevated; SendInput would be dropped".to_string(),
                );
            }
            // A minimized, vanished or undersized window cannot be played from observations.
            let geometry = calibrate_window_geometry(edge.client_width, edge.client_height);
            if let Some(reason) = geometry.failure_reason() {
                return make_hard_block(format!("window calibration failed: {reason}"));
            }
        }
        // Enforce pinned manifest build fingerprints by default even when the caller omits
        // expected_build_fingerprint / expected_image_sha256 (ADAPTER-STALE-PIN).
        let effective_expected_fp = packet.expected_build_fingerprint.as_deref().or_else(|| {
            manifest
                .game_build_fingerprint
                .as_deref()
                .filter(|fp| !fp.trim().is_empty() && !fp.trim().eq_ignore_ascii_case("auto"))
        });
        if let Some(expected_fp) = effective_expected_fp {
            let rule = TargetIdentityRule {
                expected_build_fingerprint: expected_fp.to_string(),
                expected_image_sha256: packet.expected_image_sha256.clone(),
            };
            match verify_target_identity(probe, hwnd, &manifest, &rule) {
                Ok(sample) => resolved_pid = Some(sample.process_id),
                Err(err) => return make_hard_block(err),
            }
        } else if packet.expected_image_sha256.is_some() {
            return make_hard_block(
                "expected_image_sha256 cannot be checked against an unpinned manifest".to_string(),
            );
        } else if resolved_pid.is_none() {
            resolved_pid = probe
                .sample_hwnd(hwnd)
                .map(|s| s.process_id)
                .filter(|p| *p != 0);
        }
    }

    // Parse hud-calib.json if present to validate ROI definitions at reference 1280x720.
    let hud_calib_path = ws_dir.join("hud-calib.json");
    let hud_roi_count = if hud_calib_path.is_file() {
        match fs::read_to_string(&hud_calib_path)
            .map_err(|e| e.to_string())
            .and_then(|raw| parse_hud_calib_rois(&raw, 1280, 720, None))
        {
            Ok(rois) => rois.len(),
            Err(err) => return make_hard_block(format!("invalid hud-calib.json: {err}")),
        }
    } else {
        0
    };

    let mut candidate_bindings = 0usize;
    let mut unbound_entities = Vec::new();
    let mut autofill_patch_set_digest = None;
    let mut repeated_sequences = Vec::new();

    let trace_source_owned = if demo_trace_json.is_none() {
        match packet.record_path.as_deref() {
            Some(rp) if Path::new(rp).is_file() => fs::read_to_string(rp).ok(),
            _ => None,
        }
    } else {
        None
    };
    let effective_trace = demo_trace_json.or(trace_source_owned.as_deref());

    if let Some(raw_trace) = effective_trace {
        let db_idx = match knowledge_db_path {
            Some(dbp) => match build_knowledge_revision_index(
                dbp,
                &manifest.game_id,
                &manifest.pack_revision,
            ) {
                Ok(idx) => idx,
                Err(err) => return make_hard_block(err),
            },
            None => maelstrom_core::knowledge_index::KnowledgeRevisionIndex::build(
                &manifest.game_id,
                &manifest.pack_revision,
                Vec::new(),
                Vec::new(),
            ),
        };
        match build_autofill_patch_from_json(raw_trace, None, Some(&db_idx), 2) {
            Ok(patch) => {
                candidate_bindings = patch.candidates.bindings.len();
                unbound_entities = patch
                    .knowledge
                    .unbound
                    .iter()
                    .map(|u| u.entity.clone())
                    .collect();
                repeated_sequences = patch.repeated_sequences.clone();
                if let Ok(vset) = stage_autofill_as_virtual_patch_set(&patch) {
                    autofill_patch_set_digest = Some(vset.patch_set_digest);
                }
            }
            Err(err) => return make_hard_block(format!("autofill trace error: {err}")),
        }
    }

    OnboardSessionReport {
        slug: packet.slug.clone(),
        mode: packet.mode,
        profile: packet.profile,
        disposition: if in_progress {
            OnboardTerminalDisposition::InProgress
        } else {
            OnboardTerminalDisposition::Complete
        },
        resolved_hwnd,
        resolved_pid,
        build_fingerprint: manifest.game_build_fingerprint.clone(),
        live_ready,
        wgc_capture_opened: false,
        hud_roi_count,
        sensor_health_count: manifest.provides_data.len(),
        candidate_bindings,
        unbound_entities,
        autofill_patch_set_digest,
        repeated_sequences,
        cleanup_verified: !lease_held,
        audit_tip_hash: None,
        block_reason: None,
    }
}

/// Formats a `JobDeckWire` `"onboard-start"` JSON request for an [`AttachPacket`].
#[must_use]
pub fn format_onboard_start_request(packet: &AttachPacket) -> String {
    serde_json::json!({
        "command": "onboard-start",
        "packet": packet,
    })
    .to_string()
}

/// Extracts an [`OnboardSessionReport`] from a `JobDeckWire` `"onboard-start"`/`"onboard-stop"` response.
#[must_use]
pub fn parse_onboard_response_report(raw_json: &str) -> Option<OnboardSessionReport> {
    let val: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    let rep_val = val.get("report")?;
    serde_json::from_value(rep_val.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_probe::MockClientProcessProbe;
    use maelstrom_core::maelstrom_vm::ClientMemorySample;
    use maelstrom_core::onboard_packet::OnboardPermissionMode;

    #[test]
    fn evaluate_attach_packet_enforces_observe_vs_play_and_stages_autofill() {
        let tmp = tempfile::tempdir().unwrap();
        let games = tmp.path().join("games");
        let mc = games.join("minecraft");
        fs::create_dir_all(&mc).unwrap();
        fs::write(
            mc.join("manifest.json"),
            r#"{
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "0.2.0",
                "game_build_fingerprint": "auto",
                "provides_data": {
                    "vital.health_ratio": { "kind": "bar_gauge", "roi_key": "hud.hearts", "orientation": "horizontal" }
                }
            }"#,
        )
        .unwrap();

        let probe = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 9001,
                image_hash: "abc".into(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };

        // 1. Observe + DryRun succeeds cleanly even when fingerprint is "auto" and no window is open.
        let observe_pkt = AttachPacket::observe_dry_run("minecraft");
        let trace = r#"{"schemaVersion":1,"gameId":"minecraft","packRevision":"0.2.0","samples":[{"tMs":1,"event":{"type":"keyDown","token":"SPACE","intent":"Jump"},"observation":{"entities":["Zombie"]}}]}"#;
        let rep = evaluate_attach_packet(
            Some(&games),
            &observe_pkt,
            false,
            &probe,
            Some(trace),
            None,
            false,
        );
        assert_eq!(rep.disposition, OnboardTerminalDisposition::Complete);
        assert!(!rep.live_ready);
        assert_eq!(rep.sensor_health_count, 1);
        assert_eq!(rep.candidate_bindings, 1);
        assert_eq!(rep.unbound_entities, vec!["Zombie"]);
        assert!(rep.autofill_patch_set_digest.is_some());
        assert!(rep.repeated_sequences.is_empty());
        let step = |t: u32, token: &str, intent: &str| {
            format!(
                r#"{{"tMs":{t},"event":{{"type":"keyDown","token":"{token}","intent":"{intent}"}},"observation":{{}}}}"#
            )
        };
        let repeating = format!(
            r#"{{"schemaVersion":1,"gameId":"minecraft","packRevision":"0.2.0","samples":[{},{},{},{}]}}"#,
            step(1, "SPACE", "Jump"),
            step(2, "E", "Mine"),
            step(3, "SPACE", "Jump"),
            step(4, "E", "Mine")
        );
        let mined = evaluate_attach_packet(
            Some(&games),
            &observe_pkt,
            false,
            &probe,
            Some(&repeating),
            None,
            false,
        );
        assert_eq!(mined.repeated_sequences.len(), 1, "{mined:?}");
        assert_eq!(mined.repeated_sequences[0].expansion, ["Jump", "Mine"]);

        // 2. Play mode without lease or with "auto" fingerprint fails closed into HardBlock.
        let mut play_pkt = observe_pkt.clone();
        play_pkt.mode = OnboardPermissionMode::Play;
        let blocked =
            evaluate_attach_packet(Some(&games), &play_pkt, false, &probe, None, None, false);
        assert_eq!(blocked.disposition, OnboardTerminalDisposition::HardBlock);
        assert!(blocked
            .block_reason
            .as_deref()
            .unwrap_or("")
            .contains("OsGameInputLease"));
        // Calibrate sends input too, so it is held to the same lease gate.
        let mut calibrate_pkt = observe_pkt.clone();
        calibrate_pkt.mode = OnboardPermissionMode::Calibrate;
        let blocked = evaluate_attach_packet(
            Some(&games),
            &calibrate_pkt,
            false,
            &probe,
            None,
            None,
            false,
        );
        assert_eq!(blocked.disposition, OnboardTerminalDisposition::HardBlock);
        assert!(blocked
            .block_reason
            .as_deref()
            .is_some_and(|r| r.contains("OsGameInputLease")));

        // 3. A pinned manifest enforces its SHA-256 digest during onboard attach even when the
        //    AttachPacket omits expected_build_fingerprint and expected_image_sha256 (ADAPTER-STALE-PIN).
        let sha_good = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sha_bad = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        fs::write(
            mc.join("manifest.json"),
            format!(
                r#"{{
                    "schema_version": 1,
                    "game_id": "minecraft",
                    "pack_revision": "0.2.0",
                    "game_build_fingerprint": "mc-1.21.4-sha256:{sha_good}"
                }}"#
            ),
        )
        .unwrap();
        let mut pinned_pkt = AttachPacket::observe_dry_run("minecraft");
        pinned_pkt.hwnd = Some(0x4242);
        let good_probe = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 9001,
                image_hash: sha_good.into(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };
        let ok_rep = evaluate_attach_packet(
            Some(&games),
            &pinned_pkt,
            false,
            &good_probe,
            None,
            None,
            false,
        );
        assert_eq!(ok_rep.disposition, OnboardTerminalDisposition::Complete);

        let bad_probe = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 9002,
                image_hash: sha_bad.into(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };
        let bad_rep = evaluate_attach_packet(
            Some(&games),
            &pinned_pkt,
            false,
            &bad_probe,
            None,
            None,
            false,
        );
        assert_eq!(bad_rep.disposition, OnboardTerminalDisposition::HardBlock);
        assert!(bad_rep
            .block_reason
            .as_deref()
            .unwrap_or("")
            .contains("manifest pinned"));

        // 4. No window means no identity check: Play and caller expectations are refused.
        let mut unresolved = AttachPacket::observe_dry_run("minecraft");
        unresolved.mode = OnboardPermissionMode::Play;
        let play_rep = evaluate_attach_packet(
            Some(&games),
            &unresolved,
            true,
            &good_probe,
            None,
            None,
            false,
        );
        assert!(play_rep
            .block_reason
            .as_deref()
            .unwrap_or("")
            .contains("resolved target HWND"));
        unresolved.mode = OnboardPermissionMode::Observe;
        unresolved.expected_image_sha256 = Some(sha_good.into());
        let blind_rep = evaluate_attach_packet(
            Some(&games),
            &unresolved,
            false,
            &good_probe,
            None,
            None,
            false,
        );
        assert_eq!(blind_rep.disposition, OnboardTerminalDisposition::HardBlock);

        // 5. A digest expectation against an unpinned manifest is refused, not dropped.
        fs::write(
            mc.join("manifest.json"),
            r#"{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"auto"}"#,
        )
        .unwrap();
        unresolved.hwnd = Some(0x4242);
        let auto_rep = evaluate_attach_packet(
            Some(&games),
            &unresolved,
            false,
            &good_probe,
            None,
            None,
            false,
        );
        assert!(auto_rep
            .block_reason
            .as_deref()
            .unwrap_or("")
            .contains("unpinned manifest"));
    }

    #[cfg(windows)]
    #[test]
    fn play_refuses_a_window_with_no_readable_client_area() {
        let tmp = tempfile::tempdir().unwrap();
        let mc = tmp.path().join("minecraft");
        fs::create_dir_all(&mc).unwrap();
        let sha = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        fs::write(
            mc.join("manifest.json"),
            format!(
                r#"{{"schema_version":1,"game_id":"minecraft","pack_revision":"0.2.0","game_build_fingerprint":"mc-1.21.4-sha256:{sha}"}}"#
            ),
        )
        .unwrap();
        let probe = MockClientProcessProbe {
            sample: ClientMemorySample {
                process_id: 9001,
                image_hash: sha.into(),
                module_base: 0x1000,
                observed_blocks: Vec::new(),
            },
        };
        let mut packet = AttachPacket::observe_dry_run("minecraft");
        // Not a window handle, so Windows reports no client area.
        packet.hwnd = Some(0x4242);
        let observe =
            evaluate_attach_packet(Some(tmp.path()), &packet, false, &probe, None, None, false);
        assert_eq!(observe.disposition, OnboardTerminalDisposition::Complete);
        packet.mode = OnboardPermissionMode::Play;
        let play =
            evaluate_attach_packet(Some(tmp.path()), &packet, true, &probe, None, None, false);
        assert_eq!(play.disposition, OnboardTerminalDisposition::HardBlock);
        assert!(play
            .block_reason
            .unwrap_or_default()
            .starts_with("window calibration failed: Resolution 0x0"));
    }
}
