//! `calibration_runner`: Host-native closed-loop card trial & curriculum runner
//! (`PROP-HOST-CALIBRATION-RUNNER-01`, `PIPELINE.md` `P-48`).
//!
//! Moves `Before Frame -> Precondition -> Calibrate/Play Dispatch -> Settle -> After Frame ->
//! Engine Grader -> Cleanup Verify -> CalibrationTally (3-pass promotion) / Stall Repro Export ->
//! Teach-Schema Receipt` directly inside `RustJobDeckHost` so live testing, motor calibration, and
//! menu navigation run inside Maelstrom's real runtime rather than standalone `examples/*.rs` scripts.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};
use maelstrom_core::mimicry::BindingStatus;
use maelstrom_core::onboard_packet::{CalibrationTally, OnboardPermissionMode};
use maelstrom_core::virtual_patch::{
    sha256_hex, CandidateHunkSpec, CandidatePatchSet, PatchProvenance,
};
use maelstrom_reflex::flow_kinematics::{
    classify_horizontal_parallax_bgra, estimate_center_shift_bgra, estimate_radial_zoom_bgra,
    evaluate_drop_ahead_cliff_bgra, HorizontalMotionMode, RadialMotionClass,
};
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.calibration.host-runner",
        inputs: &[
            "card-trial-request",
            "curriculum-spec",
            "before-bgra",
            "after-bgra",
        ],
        outputs: &[
            "card-trial-receipt",
            "curriculum-report",
            "candidate-patch-set",
        ],
        subscribes: &[DataTopic::Context, DataTopic::Governance],
        publishes: &[DataTopic::Actions],
    }],
    calls: &[
        "reflex.vision.flow-kinematics",
        "platform.vision.ocr-words",
        "platform.actuation.leaf-execute",
    ],
};

/// Default consecutive failures before a calibration trial stalls and writes an offline repro bundle.
pub const DEFAULT_STALL_AFTER_FAILURES: u32 = 5;

/// Universal destructive / settings / store / multiplayer menu labels blocked fail-closed during
/// automated menu probing and calibration (`AGENTS.md` & `MINECRAFT_TRAINING_PLAN.md` §1).
const PROHIBITED_MENU_TOKENS: &[&str] = &[
    "delete",
    "erase",
    "reset",
    "overwrite",
    "purchase",
    "buy",
    "shop",
    "store",
    "marketplace",
    "minecoins",
    "realms",
    "server",
    "multiplayer",
    "sign in",
    "sign out",
    "account",
    "volume",
    "audio",
    "keybinds",
    "controls",
    "uninstall",
    "quit game",
    "exit game",
];

/// Returns `true` when `label` matches any prohibited destructive, purchase, settings-mutation, or
/// multiplayer menu token (`keep_out` safety floor).
pub fn is_prohibited_menu_label(label: &str) -> bool {
    let norm = label.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return true;
    }
    PROHIBITED_MENU_TOKENS.iter().any(|tok| norm.contains(tok))
}

/// Built-in deterministic visual/spatial grader kinds addressable from `curriculum.json` or `"run-card"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualTrialGraderKind {
    /// Camera look shifted center viewport by `>= 2.0 px` with alignment confidence `>= 0.20`.
    PhaseShiftNonzero,
    /// Camera return trial aligned back within `<= 3.5 px` of start frame.
    PhaseShiftReturnOrigin,
    /// Focus-of-Expansion looming (`zoom > 1.007` with `zoom_gain >= 0.07`).
    RadialZoomForward,
    /// Focus-of-Expansion contraction (`zoom < 0.993` with `zoom_gain >= 0.07`).
    RadialZoomBackward,
    /// Depth-parallax horizontal shear classifies `FpsStrafeLeft` or `FpsStrafeRight`.
    ParallaxFpsStrafe,
    /// Uniform sky+ground horizontal shift classifies `YawOrTankTurnLeft` or `YawOrTankTurnRight`.
    ParallaxYawOrTankTurn,
    /// Pitched-down step-ahead band is continuous and free of lava/void hazards.
    DropAheadSafe,
    /// Measurable frame change (`mean_abs_diff >= 1.5`) for UI modal/slot toggles.
    AnyFrameChange,
}

impl VisualTrialGraderKind {
    /// Parses a grader identifier string, failing closed on unknown tokens.
    pub fn parse_str(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "phase_shift_nonzero" | "phase_shift" => Ok(Self::PhaseShiftNonzero),
            "phase_shift_return_origin" | "return_origin" => Ok(Self::PhaseShiftReturnOrigin),
            "radial_zoom_forward" | "zoom_forward" => Ok(Self::RadialZoomForward),
            "radial_zoom_backward" | "zoom_backward" => Ok(Self::RadialZoomBackward),
            "parallax_fps_strafe" | "parallax_strafe" => Ok(Self::ParallaxFpsStrafe),
            "parallax_yaw_or_tank_turn" | "parallax_yaw" => Ok(Self::ParallaxYawOrTankTurn),
            "drop_ahead_safe" => Ok(Self::DropAheadSafe),
            "any_frame_change" => Ok(Self::AnyFrameChange),
            other => Err(format!("unsupported visual grader '{other}'")),
        }
    }
}

/// Graded visual outcome for a single closed-loop host trial.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualGradeVerdict {
    /// Whether the measured frame effect matched the predicted physical postcondition.
    pub passed: bool,
    /// Grader kind applied.
    pub grader: VisualTrialGraderKind,
    /// Concise human/machine explanation and measured scalar telemetry.
    pub detail: String,
    /// Optional measured scalar metric (e.g., `dx_px` or `zoom_factor`).
    pub primary_metric: f64,
}

/// Grades `(before_bgra, after_bgra)` at `(width, height)` using the requested engine grader.
pub fn grade_visual_trial(
    grader: VisualTrialGraderKind,
    before_bgra: &[u8],
    after_bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<VisualGradeVerdict, String> {
    match grader {
        VisualTrialGraderKind::PhaseShiftNonzero => {
            let est = estimate_center_shift_bgra(before_bgra, after_bgra, width, height, 24)
                .map_err(str::to_string)?;
            let mag = (est.dx_px * est.dx_px + est.dy_px * est.dy_px).sqrt();
            let passed = mag >= 2.0 && est.confidence >= 0.20;
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!(
                    "shift=({:.2},{:.2})px mag={:.2}px conf={:.2}",
                    est.dx_px, est.dy_px, mag, est.confidence
                ),
                primary_metric: mag,
            })
        }
        VisualTrialGraderKind::PhaseShiftReturnOrigin => {
            let est = estimate_center_shift_bgra(before_bgra, after_bgra, width, height, 24)
                .map_err(str::to_string)?;
            let mag = (est.dx_px * est.dx_px + est.dy_px * est.dy_px).sqrt();
            let passed = mag <= 3.5 && est.best_mad <= 14.0;
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!("return_residual={mag:.2}px mad={:.2}", est.best_mad),
                primary_metric: mag,
            })
        }
        VisualTrialGraderKind::RadialZoomForward => {
            let est = estimate_radial_zoom_bgra(before_bgra, after_bgra, width, height)
                .map_err(str::to_string)?;
            let passed = est.direction == RadialMotionClass::ForwardExpansion;
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!(
                    "zoom={:.4} gain={:.3} dir={:?}",
                    est.zoom_factor, est.zoom_gain, est.direction
                ),
                primary_metric: est.zoom_factor,
            })
        }
        VisualTrialGraderKind::RadialZoomBackward => {
            let est = estimate_radial_zoom_bgra(before_bgra, after_bgra, width, height)
                .map_err(str::to_string)?;
            let passed = est.direction == RadialMotionClass::BackwardContraction;
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!(
                    "zoom={:.4} gain={:.3} dir={:?}",
                    est.zoom_factor, est.zoom_gain, est.direction
                ),
                primary_metric: est.zoom_factor,
            })
        }
        VisualTrialGraderKind::ParallaxFpsStrafe => {
            let est = classify_horizontal_parallax_bgra(before_bgra, after_bgra, width, height)
                .map_err(str::to_string)?;
            let passed = matches!(
                est.mode,
                HorizontalMotionMode::FpsStrafeLeft | HorizontalMotionMode::FpsStrafeRight
            );
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!(
                    "upper_dx={:.2} lower_dx={:.2} shear={:.2} mode={:?}",
                    est.upper_dx_px, est.lower_dx_px, est.vertical_shear_px, est.mode
                ),
                primary_metric: est.vertical_shear_px,
            })
        }
        VisualTrialGraderKind::ParallaxYawOrTankTurn => {
            let est = classify_horizontal_parallax_bgra(before_bgra, after_bgra, width, height)
                .map_err(str::to_string)?;
            let passed = matches!(
                est.mode,
                HorizontalMotionMode::YawOrTankTurnLeft | HorizontalMotionMode::YawOrTankTurnRight
            );
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!(
                    "upper_dx={:.2} lower_dx={:.2} mode={:?}",
                    est.upper_dx_px, est.lower_dx_px, est.mode
                ),
                primary_metric: est.lower_dx_px,
            })
        }
        VisualTrialGraderKind::DropAheadSafe => {
            let rep = evaluate_drop_ahead_cliff_bgra(after_bgra, width, height)
                .map_err(str::to_string)?;
            Ok(VisualGradeVerdict {
                passed: rep.safe_to_step,
                grader,
                detail: format!(
                    "reason={} edge={:.2} lava={:.3} void={:.3}",
                    rep.reason,
                    rep.foreground_edge_density,
                    rep.lava_or_fire_fraction,
                    rep.void_dark_fraction
                ),
                primary_metric: rep.foreground_edge_density,
            })
        }
        VisualTrialGraderKind::AnyFrameChange => {
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|p| p.checked_mul(4))
                .ok_or_else(|| String::from("frame size overflow"))?;
            if before_bgra.len() != expected || after_bgra.len() != expected || expected == 0 {
                return Err(String::from("invalid bgra buffer size"));
            }
            let mut sum = 0u64;
            let mut count = 0u64;
            for (b, a) in before_bgra.chunks_exact(4).zip(after_bgra.chunks_exact(4)) {
                sum += u64::from(b[0].abs_diff(a[0]))
                    + u64::from(b[1].abs_diff(a[1]))
                    + u64::from(b[2].abs_diff(a[2]));
                count += 3;
            }
            let mad = sum as f64 / (count.max(1)) as f64;
            let passed = mad >= 1.5;
            Ok(VisualGradeVerdict {
                passed,
                grader,
                detail: format!("rgb_mad={mad:.3}"),
                primary_metric: mad,
            })
        }
    }
}

/// Relative mouse look specification inside a declarative curriculum trial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelativeLookTrialSpec {
    /// Horizontal mouse delta counts.
    pub dx: i32,
    /// Vertical mouse delta counts.
    pub dy: i32,
    /// Per-step clamp (`<= 200` default).
    #[serde(default = "default_max_step_px")]
    pub max_step_px: i32,
}

const fn default_max_step_px() -> i32 {
    200
}

/// Declarative single trial inside `games/<slug>/curriculum.json` or `"run-card"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurriculumTrialSpec {
    /// Stable trial identifier (e.g. `"yaw_right_100"` or `"move_forward_pulse"`).
    pub trial_id: String,
    /// Optional manifest function binding ID (`"MoveForward"`, `"Jump"`, etc.).
    #[serde(default)]
    pub action_id: Option<String>,
    /// Optional guarded relative camera impulse.
    #[serde(default)]
    pub relative_look: Option<RelativeLookTrialSpec>,
    /// Optional menu button label to resolve via OCR + control-face geometry and click once.
    #[serde(default)]
    pub click_label: Option<String>,
    /// Key/button hold dwell in milliseconds.
    #[serde(default)]
    pub hold_ms: u64,
    /// Post-actuation frame-settle wait in milliseconds before grabbing the `After` frame.
    #[serde(default)]
    pub settle_ms: u64,
    /// Require `evaluate_drop_ahead_cliff_bgra` pass on `Before` frame prior to dispatch.
    #[serde(default)]
    pub require_drop_ahead_safe: bool,
    /// Visual grader identifier (`"phase_shift_nonzero"`, `"radial_zoom_forward"`, etc.).
    pub grader: String,
}

/// One stage in `games/<slug>/curriculum.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurriculumStageSpec {
    /// Stage identifier (e.g. `"stage1_look_yaw"`).
    pub stage_id: String,
    /// Human-readable description of what this stage calibrates/verifies.
    #[serde(default)]
    pub description: String,
    /// Ordered trials required to graduate this stage.
    pub trials: Vec<CurriculumTrialSpec>,
}

/// Top-level `games/<slug>/curriculum.json` schema (`PROP-HOST-CALIBRATION-RUNNER-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurriculumSpec {
    /// Schema revision (`1`).
    pub schema_version: u32,
    /// Target game pack identifier (`"minecraft"`, `"wizard101"`, `"dodge"`).
    pub game_id: String,
    /// Consecutive clean passes required to graduate (`default = 3`).
    #[serde(default = "default_graduate_after")]
    pub graduate_after: u32,
    /// Consecutive failures that stall and export an offline repro receipt (`default = 5`).
    #[serde(default = "default_stall_after")]
    pub stall_after: u32,
    /// Ordered curriculum stages.
    pub stages: Vec<CurriculumStageSpec>,
}

const fn default_graduate_after() -> u32 {
    3
}

const fn default_stall_after() -> u32 {
    DEFAULT_STALL_AFTER_FAILURES
}

/// Receipt recorded per `"run-card"` trial and returned to callers / persisted in teach-schema JSONL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardTrialReceipt {
    /// Trial or card identifier.
    pub trial_id: String,
    /// Binding or action key tallied (`"MoveForward"`, `"TurnCamera"`, etc.).
    pub binding_key: String,
    /// Active permission mode (`Calibrate` or `Play`).
    pub mode: OnboardPermissionMode,
    /// Whether dispatch + cleanup + visual grading all succeeded.
    pub passed: bool,
    /// Whether `live_actuator.is_clean()` held post-trial.
    pub cleanup_verified: bool,
    /// Current consecutive pass streak for `binding_key`.
    pub passes_in_a_row: u32,
    /// Current consecutive failure streak for `binding_key`.
    pub failures_in_a_row: u32,
    /// Resulting binding status (`Verified` once 3 consecutive `Calibrate` passes complete).
    pub binding_status: BindingStatus,
    /// `true` on the exact trial that promoted `Provisional`/`Candidate` -> `Verified`.
    pub promoted_to_verified: bool,
    /// `true` when `failures_in_a_row >= stall_after` triggered an offline repro export.
    pub stalled: bool,
    /// Optional path to exported stall bundle JSON when `stalled == true`.
    pub stall_bundle_path: Option<String>,
    /// Optional staged `CandidatePatchSet` ID when `promoted_to_verified == true`.
    pub promotion_patch_id: Option<String>,
    /// Detailed grader output.
    pub grade_detail: String,
    /// Measured primary metric from the visual grader.
    pub primary_metric: f64,
    /// Monotonic timestamp (ms).
    pub timestamp_ms: u64,
}

/// Persistent host-owned calibration tally and failure-streak ledger (`P-48`).
#[derive(Debug, Default)]
pub struct HostCalibrationLedger {
    tallies: BTreeMap<String, CalibrationTally>,
    failure_streaks: BTreeMap<String, u32>,
}

impl HostCalibrationLedger {
    /// Records one completed trial outcome under `mode`, persisting a teach-schema JSONL receipt,
    /// emitting a `CandidatePatchSet` + `AuditChainRecord` on `3`-pass promotion, and exporting a
    /// stall repro bundle on `stall_after` consecutive failures.
    #[allow(clippy::too_many_arguments)]
    pub fn record_trial_outcome(
        &mut self,
        data_root: &Path,
        manifest: &AdapterManifest,
        manifest_raw_json: Option<&str>,
        trial_id: &str,
        binding_key: &str,
        initial_status: BindingStatus,
        mode: OnboardPermissionMode,
        passed: bool,
        cleanup_verified: bool,
        grade_detail: &str,
        primary_metric: f64,
        stall_after: u32,
        now_ms: u64,
    ) -> Result<CardTrialReceipt, String> {
        let effective_pass = passed && cleanup_verified;
        let tally = self
            .tallies
            .entry(binding_key.to_string())
            .or_insert_with(|| CalibrationTally::new(initial_status));
        let status_before = tally.status;
        let status_after = if mode == OnboardPermissionMode::Calibrate {
            tally.record(effective_pass)
        } else {
            if effective_pass {
                tally.passes_in_a_row = tally.passes_in_a_row.saturating_add(1);
            } else {
                tally.passes_in_a_row = 0;
            }
            tally.status
        };
        let passes_in_a_row = tally.passes_in_a_row;

        let fail_streak = self
            .failure_streaks
            .entry(binding_key.to_string())
            .or_insert(0);
        if effective_pass {
            *fail_streak = 0;
        } else {
            *fail_streak = fail_streak.saturating_add(1);
        }
        let failures_in_a_row = *fail_streak;

        let promoted_to_verified = mode == OnboardPermissionMode::Calibrate
            && status_before != BindingStatus::Verified
            && status_after == BindingStatus::Verified;

        let mut promotion_patch_id = None;
        if promoted_to_verified {
            let raw_str = manifest_raw_json.unwrap_or("{}");
            let base_digest = sha256_hex(raw_str.as_bytes());
            let patch_id = format!("calib-promote-{}-{binding_key}-{now_ms}", manifest.game_id);
            let search_block = if raw_str.contains("\"status\": \"Candidate\"") {
                String::from("\"status\": \"Candidate\"")
            } else if raw_str.contains("\"status\": \"Provisional\"") {
                String::from("\"status\": \"Provisional\"")
            } else {
                raw_str.to_string()
            };
            let replace_block = if search_block.starts_with("\"status\":") {
                String::from("\"status\": \"Verified\"")
            } else {
                format!("{raw_str}\n")
            };
            let patch = CandidatePatchSet::build(
                PatchProvenance {
                    generator_id: String::from("host_calibration_runner_v1"),
                    source_trace_digest: sha256_hex(grade_detail.as_bytes()),
                    target_workspace_slug: manifest.game_id.clone(),
                },
                vec![CandidateHunkSpec {
                    file_path: format!("games/{}/manifest.json", manifest.game_id),
                    base_digest: Some(base_digest),
                    search_block,
                    replace_block,
                    rationale: format!(
                        "Calibrate promoted '{binding_key}' after {passes_in_a_row} consecutive measured passes ({grade_detail})"
                    ),
                }],
            )
            .map_err(|e| format!("build CandidatePatchSet: {e:?}"))?;
            let patches_dir = data_root.join("calibration_promotions");
            fs::create_dir_all(&patches_dir)
                .map_err(|e| format!("create calibration_promotions: {e}"))?;
            let patch_json = serde_json::to_string_pretty(&patch)
                .map_err(|e| format!("serialize CandidatePatchSet: {e}"))?;
            fs::write(patches_dir.join(format!("{patch_id}.json")), patch_json)
                .map_err(|e| format!("write CandidatePatchSet: {e}"))?;
            let _ = crate::audit_chain::append_chained_event(
                &data_root.join("calibration.audit.jsonl"),
                &format!("tick_ms:{now_ms}"),
                "calibrate.promote_verified",
                serde_json::json!({
                    "game_id": manifest.game_id,
                    "binding_key": binding_key,
                    "passes_in_a_row": passes_in_a_row,
                    "patch_id": patch_id,
                    "grade_detail": grade_detail,
                }),
            );
            promotion_patch_id = Some(patch_id);
        }

        let stall_limit = stall_after.max(1);
        let stalled = failures_in_a_row >= stall_limit;
        let mut stall_bundle_path = None;
        if stalled {
            let stalls_dir = data_root.join("calibration_stalls");
            fs::create_dir_all(&stalls_dir)
                .map_err(|e| format!("create calibration_stalls: {e}"))?;
            let file_path = stalls_dir.join(format!("{binding_key}-stall-{now_ms}.json"));
            let bundle = serde_json::json!({
                "schema_version": 1,
                "game_id": manifest.game_id,
                "trial_id": trial_id,
                "binding_key": binding_key,
                "failures_in_a_row": failures_in_a_row,
                "cleanup_verified": cleanup_verified,
                "last_grade_detail": grade_detail,
                "primary_metric": primary_metric,
                "timestamp_ms": now_ms,
                "action_required": "inspect_offline_replay_before_retrying_live",
            });
            let raw = serde_json::to_string_pretty(&bundle)
                .map_err(|e| format!("serialize stall bundle: {e}"))?;
            fs::write(&file_path, raw).map_err(|e| format!("write stall bundle: {e}"))?;
            stall_bundle_path = Some(file_path.to_string_lossy().into_owned());
        }

        let receipt = CardTrialReceipt {
            trial_id: trial_id.to_string(),
            binding_key: binding_key.to_string(),
            mode,
            passed: effective_pass,
            cleanup_verified,
            passes_in_a_row,
            failures_in_a_row,
            binding_status: status_after,
            promoted_to_verified,
            stalled,
            stall_bundle_path,
            promotion_patch_id,
            grade_detail: grade_detail.to_string(),
            primary_metric,
            timestamp_ms: now_ms,
        };

        fs::create_dir_all(data_root).map_err(|e| format!("create data_root: {e}"))?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(data_root.join("calibration_trials.jsonl"))
            .map_err(|e| format!("open calibration_trials.jsonl: {e}"))?;
        let line =
            serde_json::to_string(&receipt).map_err(|e| format!("serialize trial receipt: {e}"))?;
        writeln!(f, "{line}").map_err(|e| format!("append trial receipt: {e}"))?;

        Ok(receipt)
    }
}

/// Resolves a visible non-prohibited UI button/label center `[x, y]` in frame pixels by combining
/// [`crate::ocr_words::recognize_lines_tiled`] with high-contrast light control face OCR
/// ([`maelstrom_reflex::menu_controls::light_control_faces`]), failing closed on prohibited,
/// missing, or ambiguous labels.
pub fn resolve_menu_label_frame_center(
    bgra: &[u8],
    width: u32,
    height: u32,
    label: &str,
) -> Result<[u32; 2], String> {
    if is_prohibited_menu_label(label) {
        return Err(format!(
            "menu label '{label}' is blocked by keep_out safety floor"
        ));
    }
    let mut lines = crate::ocr_words::recognize_lines_tiled(bgra, width, height)?;
    if let Ok(center) = crate::ocr_words::label_center(&lines, label) {
        return Ok(center);
    }

    // Light control-face high-contrast pass (ported into engine from retired menu_hop logic).
    let faces =
        maelstrom_reflex::menu_controls::light_control_faces(bgra, width as usize, height as usize)
            .map_err(str::to_string)?;
    for face in faces {
        let fw = face.right.saturating_sub(face.left);
        let fh = face.bottom.saturating_sub(face.top);
        if fw < 16 || fh < 10 {
            continue;
        }
        let (dx, dy) = (fw / 24, fh / 8);
        let cw = fw.saturating_sub(2 * dx);
        let ch = fh.saturating_sub(2 * dy);
        if cw < 8 || ch < 8 {
            continue;
        }
        let mut crop = Vec::with_capacity(cw * ch * 4);
        for y in (face.top + dy)..(face.bottom.saturating_sub(dy)) {
            for x in (face.left + dx)..(face.right.saturating_sub(dx)) {
                let i = 4 * (y * width as usize + x);
                let min_ch = bgra[i].min(bgra[i + 1]).min(bgra[i + 2]);
                let ink = 255u8.saturating_sub(min_ch);
                let level = 255u8.saturating_sub(ink.saturating_sub(6).saturating_mul(7));
                crop.extend_from_slice(&[level, level, level, 255]);
            }
        }
        if let Ok(face_lines) = crate::ocr_words::recognize_lines(&crop, cw as u32, ch as u32) {
            let text = face_lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if !text.trim().is_empty() {
                lines.push(crate::ocr_words::OcrLine {
                    text,
                    bounds: [
                        face.left as u32,
                        face.top as u32,
                        face.right as u32,
                        face.bottom as u32,
                    ],
                    words: Vec::new(),
                });
            }
        }
    }

    crate::ocr_words::label_center(&lines, label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prohibited_menu_labels_fail_closed_and_calibration_ledger_promotes_after_three_passes() {
        assert!(is_prohibited_menu_label("Delete World"));
        assert!(is_prohibited_menu_label("Marketplace"));
        assert!(is_prohibited_menu_label("Audio Volume"));
        assert!(is_prohibited_menu_label("Realms"));
        assert!(!is_prohibited_menu_label("Play"));
        assert!(!is_prohibited_menu_label("Resume Game"));

        let tmp = tempfile::tempdir().expect("tempdir");
        let manifest_raw = r#"{
            "schema_version": 1,
            "game_id": "minecraft",
            "pack_revision": "0.2.0",
            "game_build_fingerprint": "9138ed5c5a213c3de891f56693542c6de1f5258b04fac4889ac37233785a700e",
            "requires_functions": {
                "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Candidate", "provenance": "ManualSeed" }
            }
        }"#;
        let manifest = AdapterManifest::from_json(manifest_raw).expect("manifest");
        let mut ledger = HostCalibrationLedger::default();

        // 2 passes followed by 1 fail resets pass streak without promoting.
        let r1 = ledger
            .record_trial_outcome(
                tmp.path(),
                &manifest,
                Some(manifest_raw),
                "t1",
                "MoveForward",
                BindingStatus::Candidate,
                OnboardPermissionMode::Calibrate,
                true,
                true,
                "zoom=1.02",
                1.02,
                5,
                100,
            )
            .expect("r1");
        assert_eq!(r1.passes_in_a_row, 1);
        assert!(!r1.promoted_to_verified);

        let _ = ledger
            .record_trial_outcome(
                tmp.path(),
                &manifest,
                Some(manifest_raw),
                "t2",
                "MoveForward",
                BindingStatus::Candidate,
                OnboardPermissionMode::Calibrate,
                false,
                true,
                "zoom=1.00",
                1.0,
                5,
                200,
            )
            .expect("r2");

        // Now 3 consecutive clean passes promote Candidate -> Verified and emit CandidatePatchSet.
        for (idx, ts) in [(1, 300), (2, 400), (3, 500)] {
            let rec = ledger
                .record_trial_outcome(
                    tmp.path(),
                    &manifest,
                    Some(manifest_raw),
                    "t_pass",
                    "MoveForward",
                    BindingStatus::Candidate,
                    OnboardPermissionMode::Calibrate,
                    true,
                    true,
                    "zoom=1.03",
                    1.03,
                    5,
                    ts,
                )
                .expect("pass rec");
            assert_eq!(rec.passes_in_a_row, idx);
            if idx == 3 {
                assert!(rec.promoted_to_verified);
                assert_eq!(rec.binding_status, BindingStatus::Verified);
                assert!(rec.promotion_patch_id.is_some());
            }
        }

        // 5 consecutive failures on another candidate trigger stall bundle export.
        for i in 1..=5 {
            let rec = ledger
                .record_trial_outcome(
                    tmp.path(),
                    &manifest,
                    Some(manifest_raw),
                    "t_fail",
                    "Jump",
                    BindingStatus::Candidate,
                    OnboardPermissionMode::Calibrate,
                    false,
                    true,
                    "no_shift",
                    0.0,
                    5,
                    600 + i * 10,
                )
                .expect("fail rec");
            if i == 5 {
                assert!(rec.stalled);
                assert!(rec.stall_bundle_path.is_some());
            }
        }
    }
}
