//! `autocalibrate`: Zero-prior 5-stage `OnboardingFSM` commissioning coordinator & `SQCF`
//! qualification record emitter (`PROP-AUTONOMOUS-COMMISSIONING-01`, `PROP-SQVS-QUALIFICATION-01`).
//!
//! Connects Stage-0 anti-cheat/config recon ([`maelstrom_core::engine_profiler::OnboardingFsm`]),
//! Stage-2 Auto-Font-Atlas ([`crate::font_bootstrap`]), Stage-3 camera-pan kinematics + active HUD
//! widget discovery ([`crate::hud_discovery`], [`maelstrom_reflex::flow_kinematics`]), and
//! standardized `SQCF` commissioning report generation inside `RustJobDeckHost`.

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};
use maelstrom_core::engine_profiler::{
    ControlTopology, OnboardingFsm, OnboardingStage, SelfCalibratedKinematics,
};
use maelstrom_core::onboard_packet::OnboardPermissionMode;
use maelstrom_reflex::flow_kinematics::{
    classify_horizontal_parallax_bgra, estimate_center_shift_bgra, HorizontalMotionMode,
};
use serde::{Deserialize, Serialize};

use crate::hud_discovery::{discover_hud_widgets_from_camera_pan, HudDiscoveryReport};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.calibration.autocalibrate",
        inputs: &["onboarding-fsm", "pan-frame-pair", "horizontal-probe-pair"],
        outputs: &[
            "self-calibrated-kinematics",
            "hud-discovery-report",
            "sqcf-markdown",
        ],
        subscribes: &[DataTopic::Context, DataTopic::Governance],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &[
        "core.onboard.engine-autoprofiler",
        "reflex.vision.flow-kinematics",
        "platform.vision.hud-discovery",
        "platform.vision.font-bootstrap",
    ],
};

/// Phase-correlation confidence below which a look response counts as unreadable; the same
/// floor the `phase_shift_nonzero` grader uses (`calibration_runner`).
const MIN_LOOK_CONFIDENCE: f64 = 0.20;

/// Input sample bundle for Stage-3 Somatic Camera + HUD + Topology identification.
pub struct SomaticCalibrationFrames<'a> {
    /// Baseline frame prior to camera impulse.
    pub before_look_bgra: &'a [u8],
    /// Frame captured after `mouse_dx_counts` horizontal gaze impulse.
    pub after_look_bgra: &'a [u8],
    /// Optional frame captured after `A`/`D` horizontal key pulse (separates `FpsStrafe` vs `TankTurn`).
    pub after_lateral_key_bgra: Option<&'a [u8]>,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Horizontal mouse delta counts sent during the gaze impulse (`!= 0`).
    pub mouse_dx_counts: i32,
    /// Assumed horizontal field-of-view in radians (`default ~ 1.5708` = `90 deg` when unknown).
    pub assumed_hfov_rad: f64,
    /// Whether RMB was held to achieve camera rotation.
    pub rmb_held_for_orbit: bool,
    /// Measured minimum reliable tap duration (`ms`).
    pub min_reliable_tap_ms: u64,
    /// Measured post-key-release optical-flow stopping slip ratio (`[0.0, 1.0]`).
    pub stopping_slip_ratio: f64,
}

/// Combined Stage-3 somatic kinematics + zero-motion HUD widget discovery output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SomaticCalibrationOutcome {
    /// Resulting commissioning stage (`SpatialSelfPlay` or `CommissionedReady`).
    pub stage: OnboardingStage,
    /// Empirically solved camera & locomotion kinematics.
    pub kinematics: SelfCalibratedKinematics,
    /// Auto-segmented screen-pinned HUD widgets from the camera impulse.
    pub hud_report: HudDiscoveryReport,
}

/// Evaluates Stage-3 camera impulse & lateral key response frames on an [`OnboardingFsm`] that has
/// entered [`OnboardingStage::SomaticCalibration`], solving [`SelfCalibratedKinematics`] and
/// extracting zero-motion HUD widgets simultaneously.
pub fn evaluate_somatic_calibration_frames(
    fsm: &mut OnboardingFsm,
    permission: OnboardPermissionMode,
    samples: &SomaticCalibrationFrames<'_>,
    tether_radius_cm: u32,
) -> Result<SomaticCalibrationOutcome, String> {
    if !permission.actuates() {
        return Err(String::from(
            "Observe mode cannot commit actuating somatic calibration",
        ));
    }
    if fsm.stage != OnboardingStage::SomaticCalibration {
        return Err(format!(
            "OnboardingFsm must be in SomaticCalibration (current: {:?})",
            fsm.stage
        ));
    }
    if samples.mouse_dx_counts == 0 || samples.width == 0 {
        return Err(String::from("non-zero mouse_dx_counts and width required"));
    }

    let shift = estimate_center_shift_bgra(
        samples.before_look_bgra,
        samples.after_look_bgra,
        samples.width,
        samples.height,
        32,
    )
    .map_err(str::to_string)?;
    // An unreadable look response is not "no camera": committing a near-zero gain from it would
    // advance commissioning on a guess. Same confidence floor as the `phase_shift_nonzero`
    // grader in `calibration_runner`.
    if shift.confidence < MIN_LOOK_CONFIDENCE {
        return Err(format!(
            "look response unreadable (confidence {:.2} < {MIN_LOOK_CONFIDENCE})",
            shift.confidence
        ));
    }

    let hud_report = discover_hud_widgets_from_camera_pan(
        samples.before_look_bgra,
        samples.after_look_bgra,
        samples.width,
        samples.height,
    )?;

    let hfov = if samples.assumed_hfov_rad.is_finite() && samples.assumed_hfov_rad > 0.2 {
        samples.assumed_hfov_rad
    } else {
        std::f64::consts::FRAC_PI_2
    };
    let rad_per_px = hfov / f64::from(samples.width);
    let rad_per_count_x =
        (shift.dx_px.abs() * rad_per_px) / f64::from(samples.mouse_dx_counts.unsigned_abs());

    let detected_topology = if samples.rmb_held_for_orbit {
        ControlTopology::RmbOrbit3D
    } else if let Some(lat_bgra) = samples.after_lateral_key_bgra {
        // Only a measured strafe means first/third person; a lateral key that moved nothing, or
        // a response that could not be classified, fails instead of defaulting to it.
        let p = classify_horizontal_parallax_bgra(
            samples.before_look_bgra,
            lat_bgra,
            samples.width,
            samples.height,
        )
        .map_err(|e| format!("lateral key response unreadable: {e}"))?;
        match p.mode {
            HorizontalMotionMode::YawOrTankTurnLeft | HorizontalMotionMode::YawOrTankTurnRight => {
                ControlTopology::TankTurnKeyboard
            }
            HorizontalMotionMode::FpsStrafeLeft | HorizontalMotionMode::FpsStrafeRight => {
                ControlTopology::FirstOrThirdPersonGazeLock
            }
            HorizontalMotionMode::Stationary => {
                return Err(String::from(
                    "lateral key produced no motion; topology not identified",
                ))
            }
        }
    } else if rad_per_count_x > 1e-5 {
        ControlTopology::FirstOrThirdPersonGazeLock
    } else {
        ControlTopology::PureCursorInterface
    };

    // Measured here: topology, horizontal gain, and the caller's tap/slip measurements. NOT
    // measured: vertical gain (copied from horizontal), Y inversion (assumed off) and smoothing
    // lag (assumed one 60 Hz frame). These are defaults until a pitch trial measures them.
    let kinematics = SelfCalibratedKinematics {
        detected_topology,
        rad_per_mouse_count_x: rad_per_count_x,
        rad_per_mouse_count_y: rad_per_count_x,
        invert_y: false,
        camera_smoothing_lag_ms: 16.0,
        min_reliable_tap_ms: samples.min_reliable_tap_ms.max(40),
        stopping_slip_ratio: samples.stopping_slip_ratio.clamp(0.0, 1.0),
    };
    let next_stage = fsm.commit_somatic_kinematics(kinematics.clone(), tether_radius_cm);

    Ok(SomaticCalibrationOutcome {
        stage: next_stage,
        kinematics,
        hud_report,
    })
}

/// Renders a standardized `SQCF` commissioning markdown sheet (`docs/SQVS.md` §3) from a live or
/// replayed [`OnboardingFsm`] state.
#[must_use]
pub fn generate_sqcf_markdown(
    fsm: &OnboardingFsm,
    exe_sha256: &str,
    hud_widget_count: usize,
    glyph_cluster_count: usize,
    cleanup_verified: bool,
) -> String {
    let (topo, yaw_gain, slip) = match &fsm.calibrated_kinematics {
        Some(k) => (
            format!("{:?}", k.detected_topology),
            format!("{:.6}", k.rad_per_mouse_count_x),
            format!("{:.3}", k.stopping_slip_ratio),
        ),
        None => (
            String::from("Uncalibrated"),
            String::from("n/a"),
            String::from("n/a"),
        ),
    };
    let verdict = if cleanup_verified
        && matches!(
            fsm.stage,
            OnboardingStage::SpatialSelfPlay { .. } | OnboardingStage::CommissionedReady
        ) {
        // Calibration state alone is not a qualification: that needs a recorded live run
        // (SQVS.md: "CALIBRATE / CANARY" is the calibrated tier; PLAY qualification is separate).
        "CALIBRATE / CANARY (live qualification pending)"
    } else {
        "OBSERVE / CO-PILOT ONLY"
    };

    format!(
        "# MAELSTROM STUDIO — QUALIFICATION & COMMISSIONING RECORD\n\
         - Workspace Slug: `{}`\n\
         - Target SHA-256: `{}`\n\
         - Enforced Detent Ceiling: `{}`\n\
         - Current Stage: `{:?}`\n\
         - Control Topology: `{}`\n\
         - Rotational Gain (`rad/count`): `{}` | Stop-Slip Ratio: `{}`\n\
         - Discovered HUD Widgets: `{}` | Locked Font Glyph Clusters: `{}`\n\
         - OS Key Cleanup Verified: `{}`\n\
         - Verdict: **{}**\n",
        fsm.workspace_slug,
        exe_sha256,
        fsm.max_allowed_detent,
        fsm.stage,
        topo,
        yaw_gain,
        slip,
        hud_widget_count,
        glyph_cluster_count,
        cleanup_verified,
        verdict
    )
}

/// Renders where each binding stands toward `Verified`, rebuilt from the trial receipts the
/// host appends to `<data_root>/calibration_trials.jsonl`
/// ([`maelstrom_core::calibration_restore`]). It is read from disk, so it survives host
/// restarts, unlike the in-memory ledger. Returns a note, not an error, when no trial has run.
pub fn calibration_progress_markdown(data_root: &std::path::Path) -> Result<String, String> {
    use maelstrom_core::onboard_packet::PROMOTE_AFTER_PASSES;
    let path = data_root.join("calibration_trials.jsonl");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(String::from(
                "## Calibration progress\nNo trials recorded.\n",
            ));
        }
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    let restored = maelstrom_core::calibration_restore::restore_from_receipts(&text);
    let mut out = String::from(
        "## Calibration progress\n| Binding | Status | Passes in a row | Failures in a row | Trials |\n| --- | --- | --- | --- | --- |\n",
    );
    for (key, b) in &restored.bindings {
        out.push_str(&format!(
            "| `{key}` | {:?} | {}/{PROMOTE_AFTER_PASSES} | {} | {} |\n",
            b.status, b.passes_in_a_row, b.failures_in_a_row, b.receipts
        ));
    }
    if restored.skipped_lines > 0 {
        out.push_str(&format!(
            "\n{} receipt line(s) could not be read and were skipped.\n",
            restored.skipped_lines
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_progress_is_rebuilt_from_receipts_on_disk() {
        let dir =
            std::env::temp_dir().join(format!("maelstrom-calib-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let none = calibration_progress_markdown(&dir).unwrap();
        assert!(none.contains("No trials recorded"));
        let line = r#"{"binding_key":"MoveForward","mode":"Calibrate","passes_in_a_row":2,"failures_in_a_row":0,"binding_status":"Provisional"}"#;
        std::fs::write(
            dir.join("calibration_trials.jsonl"),
            format!("{line}\n{{torn\n"),
        )
        .unwrap();
        let md = calibration_progress_markdown(&dir).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert!(
            md.contains("| `MoveForward` | Provisional | 2/3 | 0 | 1 |"),
            "{md}"
        );
        assert!(md.contains("1 receipt line(s) could not be read"));
    }

    #[test]
    fn autocalibrate_solves_kinematics_extracts_hud_and_emits_sqcf_record() {
        let (w, h) = (320u32, 200u32);
        let mut before = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let fx = x as f64 * 0.13;
                let fy = y as f64 * 0.11;
                let v = (120.0 + 55.0 * (fx.sin() * fy.cos()) + 35.0 * ((fx * 0.39 + 0.9).cos()))
                    .clamp(20.0, 230.0) as u8;
                let i = ((y * w + x) * 4) as usize;
                before[i] = v;
                before[i + 1] = v;
                before[i + 2] = v;
                before[i + 3] = 255;
            }
        }
        let mut after_look = vec![0u8; before.len()];
        for y in 0..h {
            for x in 0..w {
                let sx = (x as i32 + 12).clamp(0, w as i32 - 1) as u32;
                let dst = ((y * w + x) * 4) as usize;
                let src = ((y * w + sx) * 4) as usize;
                after_look[dst..dst + 4].copy_from_slice(&before[src..src + 4]);
            }
        }
        // Stamp static hotbar onto both frames.
        for buf in [&mut before, &mut after_look] {
            for y in 176..192 {
                for x in 64..208 {
                    let i = ((y * w + x) * 4) as usize;
                    let v = if (x - 64) % 16 == 0 || y == 176 || y == 191 {
                        235
                    } else {
                        55
                    };
                    buf[i] = v;
                    buf[i + 1] = v;
                    buf[i + 2] = v;
                    buf[i + 3] = 255;
                }
            }
        }

        let mut fsm = OnboardingFsm::new("minecraft");
        let _ = fsm.complete_cold_disk_recon(&["Minecraft.Windows.exe"], 1);
        fsm.complete_envelope_handshake(true).expect("handshake");
        fsm.try_enter_somatic_calibration(OnboardPermissionMode::Calibrate, true, true, 0)
            .expect("enter somatic");

        let outcome = evaluate_somatic_calibration_frames(
            &mut fsm,
            OnboardPermissionMode::Calibrate,
            &SomaticCalibrationFrames {
                before_look_bgra: &before,
                after_look_bgra: &after_look,
                after_lateral_key_bgra: None,
                width: w,
                height: h,
                mouse_dx_counts: 80,
                assumed_hfov_rad: std::f64::consts::FRAC_PI_2,
                rmb_held_for_orbit: false,
                min_reliable_tap_ms: 75,
                stopping_slip_ratio: 0.08,
            },
            1600,
        )
        .expect("somatic outcome");

        assert_eq!(
            outcome.kinematics.detected_topology,
            ControlTopology::FirstOrThirdPersonGazeLock
        );
        assert!(outcome.kinematics.rad_per_mouse_count_x > 0.0001);
        assert!(outcome
            .hud_report
            .widgets
            .iter()
            .any(|w| w.canonical_key == "hud.hotbar"));

        let sqcf = generate_sqcf_markdown(
            &fsm,
            "9138ed5c5a213c3de891f56693542c6de1f5258b04fac4889ac37233785a700e",
            outcome.hud_report.widgets.len(),
            12,
            true,
        );
        assert!(
            sqcf.contains("CALIBRATE / CANARY (live qualification pending)"),
            "{sqcf}"
        );
        assert!(!sqcf.contains("QUALIFIED"), "{sqcf}");

        // A lateral key that moved nothing does not default to first-person controls.
        let mut fsm = OnboardingFsm::new("minecraft");
        let _ = fsm.complete_cold_disk_recon(&["Minecraft.Windows.exe"], 1);
        fsm.complete_envelope_handshake(true).expect("handshake");
        fsm.try_enter_somatic_calibration(OnboardPermissionMode::Calibrate, true, true, 0)
            .expect("enter somatic");
        let still = evaluate_somatic_calibration_frames(
            &mut fsm,
            OnboardPermissionMode::Calibrate,
            &SomaticCalibrationFrames {
                before_look_bgra: &before,
                after_look_bgra: &after_look,
                after_lateral_key_bgra: Some(&before),
                width: w,
                height: h,
                mouse_dx_counts: 80,
                assumed_hfov_rad: std::f64::consts::FRAC_PI_2,
                rmb_held_for_orbit: false,
                min_reliable_tap_ms: 75,
                stopping_slip_ratio: 0.08,
            },
            1600,
        );
        assert!(still.is_err(), "{still:?}");
        assert_eq!(
            fsm.stage,
            OnboardingStage::SomaticCalibration,
            "no stage advance"
        );

        // Observe never commits actuating calibration.
        assert!(evaluate_somatic_calibration_frames(
            &mut fsm,
            OnboardPermissionMode::Observe,
            &SomaticCalibrationFrames {
                before_look_bgra: &before,
                after_look_bgra: &after_look,
                after_lateral_key_bgra: None,
                width: w,
                height: h,
                mouse_dx_counts: 80,
                assumed_hfov_rad: 0.0,
                rmb_held_for_orbit: false,
                min_reliable_tap_ms: 0,
                stopping_slip_ratio: 0.0,
            },
            1600,
        )
        .is_err());
    }
}
