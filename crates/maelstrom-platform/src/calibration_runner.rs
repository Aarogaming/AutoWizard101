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
    /// The game's own coordinates changed: read off the trial's before and after frames by
    /// the host (two agreeing readers each), graded by [`grade_position_moved`]. Added after a
    /// live W pulse moved 225 -> 226 while `RadialZoomForward` saw zoom 1.0000 on a scene of flat
    /// snow and distant hills (P-48, 2026-12-09). Direction is not checked.
    PositionMoved,
    /// The game's Y coordinate rose by at least one block between the trial's before and after
    /// frames, graded like [`Self::PositionMoved`] by [`grade_position`]. Added when a live Jump
    /// went -60 -> -59 on superflat while `PhaseShiftNonzero` saw 1.2 px: sky and a horizon at
    /// infinity barely move when the camera rises one block (P-48, 2026-12-09).
    PositionRose,
    /// The sky/ground horizon row ([`horizon_row_bgra`]) moved at least
    /// [`HORIZON_MIN_SHIFT_PX`]: pitch measured where the image-shift graders see nothing. On
    /// superflat a 200-count look moved the horizon about 500 px while phase matching reported
    /// shifts on the wrong axis (P-48, 2026-12-09). Inconclusive with no horizon in view.
    HorizonShift,
    /// Something in view (`crate::entity_sight`, superflat background) sits on the crosshair
    /// in the after frame: an `aim` look landed. Inconclusive with no horizon in view.
    EntityCentred,
    /// The creature on the crosshair in the before frame reacted to a hit: it flashed red,
    /// was knocked back, or is gone. Grades `Attack`; inconclusive when nothing was on the
    /// crosshair before (nothing to hit).
    HitReaction,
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
            "position_moved" => Ok(Self::PositionMoved),
            "position_rose" => Ok(Self::PositionRose),
            "horizon_shift" | "horizon" => Ok(Self::HorizonShift),
            "entity_centred" | "entity_centered" => Ok(Self::EntityCentred),
            "hit_reaction" => Ok(Self::HitReaction),
            other => Err(format!("unsupported visual grader '{other}'")),
        }
    }

    /// Graded from the HUD coordinates by the host (run-card), not from frames alone.
    pub fn is_position_graded(self) -> bool {
        matches!(self, Self::PositionMoved | Self::PositionRose)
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
    /// The grader could not measure the effect (e.g. a periodic or textureless view gave no
    /// confident image match, or the coordinates were unreadable afterwards). An inconclusive
    /// trial is reported but never counted: it neither builds nor breaks a streak.
    #[serde(default)]
    pub inconclusive: bool,
    /// Things that moved in view while the camera was still or came back (animals, mobs,
    /// villagers, other players): reported so the trial acknowledges them; graders that do
    /// not separate them leave this empty.
    #[serde(default)]
    pub observed_movers: Vec<SceneMover>,
}

/// [`grade_position`] for a `PositionMoved` trial.
pub fn grade_position_moved(
    before: Option<[i32; 3]>,
    after: Option<[i32; 3]>,
    elapsed_ms: u64,
) -> VisualGradeVerdict {
    grade_position(
        VisualTrialGraderKind::PositionMoved,
        before,
        after,
        elapsed_ms,
    )
}

/// Grades a position trial from the coordinates read off its before and after frames (`None`
/// when the readers did not agree). Passes when both reads exist, the change is physically
/// possible in `elapsed_ms` (`position_plausibility`: a read that "moved" too fast is a
/// misread, not a pass), and for `PositionMoved` the horizontal position changed by at least
/// one block, for `PositionRose` Y rose by at least one. Fails closed on any missing read and
/// on any other grader.
pub fn grade_position(
    kind: VisualTrialGraderKind,
    before: Option<[i32; 3]>,
    after: Option<[i32; 3]>,
    elapsed_ms: u64,
) -> VisualGradeVerdict {
    let verdict = |passed: bool, detail: String, metric: f64| VisualGradeVerdict {
        passed,
        grader: kind,
        detail,
        primary_metric: metric,
        inconclusive: false,
        observed_movers: Vec::new(),
    };
    let (Some(a), Some(b)) = (before, after) else {
        // Unread coordinates measure nothing (a screen or rain over the HUD): inconclusive.
        return VisualGradeVerdict {
            inconclusive: true,
            ..verdict(
                false,
                format!("position unread or readers disagree: before={before:?} after={after:?}"),
                0.0,
            )
        };
    };
    use crate::position_plausibility::{check_reads, TimedRead};
    let read = |t_ms, xyz| TimedRead {
        t_ms,
        xyz,
        discontinuity: false,
    };
    let pair = &check_reads(&[read(0, a), read(elapsed_ms.max(1), b)])[0];
    let (moved, metric) = match kind {
        VisualTrialGraderKind::PositionMoved => (
            (b[0] - a[0]).abs() + (b[2] - a[2]).abs() >= 1,
            pair.horizontal_blocks,
        ),
        VisualTrialGraderKind::PositionRose => (b[1] - a[1] >= 1, f64::from(b[1] - a[1])),
        _ => (false, 0.0),
    };
    let detail = format!(
        "{a:?} -> {b:?} horizontal={:.2} dy={} in {elapsed_ms} ms{}",
        pair.horizontal_blocks,
        pair.dy,
        if pair.suspect.is_empty() {
            String::new()
        } else {
            format!(" suspect: {}", pair.suspect.join("; "))
        }
    );
    verdict(moved && pair.suspect.is_empty(), detail, metric)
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
        // Needs the host's position reader, not frames alone: run-card grades it itself.
        VisualTrialGraderKind::PositionMoved | VisualTrialGraderKind::PositionRose => {
            Err("position graders are graded by the host's position reader (run-card)".into())
        }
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
                // Below the confidence floor nothing was measured: on superflat the ground repeats
                // every block, and six real 300-count turns (heading +120 degrees by walking)
                // matched at conf 0.00-0.01 and were counted as failed turns (2026-12-09).
                inconclusive: est.confidence < 0.20,
                observed_movers: Vec::new(),
                primary_metric: mag,
            })
        }
        VisualTrialGraderKind::EntityCentred | VisualTrialGraderKind::HitReaction => Ok(
            grade_entity_trial(grader, before_bgra, after_bgra, width, height),
        ),
        VisualTrialGraderKind::HorizonShift => {
            let (a, b) = (
                horizon_row_bgra(before_bgra, width, height),
                horizon_row_bgra(after_bgra, width, height),
            );
            let moved = match (a, b) {
                (Some(a), Some(b)) => Some(f64::from(b) - f64::from(a)),
                _ => None,
            };
            Ok(VisualGradeVerdict {
                passed: moved.is_some_and(|d| d.abs() >= HORIZON_MIN_SHIFT_PX),
                grader,
                detail: format!("horizon row {a:?} -> {b:?} (down is positive: looked up)"),
                primary_metric: moved.unwrap_or(0.0),
                // A view of only sky or only ground has no horizon to measure.
                inconclusive: moved.is_none(),
                observed_movers: Vec::new(),
            })
        }
        VisualTrialGraderKind::PhaseShiftReturnOrigin => {
            // The camera is back when the background matches tile for tile; whatever changed
            // on top of it (an animal, mob, villager, another player) is reported as a mover,
            // not taken for the camera. One global phase match let a horse walking through the
            // centre fail an exact return (112 px, 2026-12-09).
            let scene = scene_diff_bgra(before_bgra, after_bgra, width, height)
                .ok_or_else(|| "frame size mismatch".to_string())?;
            let returned = scene.camera_returned();
            let detail = format!(
                "background {}/{} tiles matched; {} mover(s){}",
                scene.matched_tiles,
                scene.textured_tiles,
                scene.movers.len(),
                scene
                    .movers
                    .iter()
                    .map(|m| format!(" [{}x{} at {},{} mad {:.0}]", m.w, m.h, m.x, m.y, m.mad))
                    .collect::<String>()
            );
            Ok(VisualGradeVerdict {
                passed: returned,
                grader,
                detail,
                primary_metric: f64::from(scene.matched_tiles)
                    / f64::from(scene.textured_tiles.max(1)),
                // Too little detail (sky only) to tell either way.
                inconclusive: scene.textured_tiles < 12,
                observed_movers: scene.movers,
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
                inconclusive: false,
                observed_movers: Vec::new(),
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
                inconclusive: false,
                observed_movers: Vec::new(),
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
                inconclusive: false,
                observed_movers: Vec::new(),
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
                inconclusive: false,
                observed_movers: Vec::new(),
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
                inconclusive: false,
                observed_movers: Vec::new(),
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
                inconclusive: false,
                observed_movers: Vec::new(),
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
    /// Why no patch was staged for a promotion (binding or status not found in the manifest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_patch_error: Option<String>,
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
        // A promotion whose manifest patch cannot be built is still receipted (the trial
        // happened) but stages no patch: the manifest on disk keeps the old status, so `Play`
        // still refuses the binding.
        let mut promotion_patch_error = None;
        let hunk = if promoted_to_verified {
            match manifest_raw_json {
                Some(raw) => promotion_hunk(raw, binding_key).map(|h| (raw, h)),
                None => Err(String::from("no manifest text to patch")),
            }
            .map_err(|e| promotion_patch_error = Some(e))
            .ok()
        } else {
            None
        };
        if let Some((raw_str, (search_block, replace_block))) = hunk {
            let base_digest = sha256_hex(raw_str.as_bytes());
            let patch_id = format!("calib-promote-{}-{binding_key}-{now_ms}", manifest.game_id);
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
            promotion_patch_error,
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

/// The search and replace blocks that set `binding_key`'s status in `requires_functions` to
/// `Verified`, and nothing else.
///
/// Why: the first version searched for the first `"status": "Candidate"` anywhere in the file.
/// The Minecraft manifest has five, so the patch applier refused every promotion as ambiguous;
/// with exactly one it would have promoted whichever binding that was (found in review,
/// 2026-12-09). The block here runs from the unique `"requires_functions"` key to the end of
/// this binding's own status value, so it matches once and touches only that binding.
/// Fails closed when the binding, its status, or a promotable status (`Candidate` or
/// `Provisional`) is not found.
fn promotion_hunk(raw: &str, binding_key: &str) -> Result<(String, String), String> {
    let err = |why: &str| Err(format!("cannot patch '{binding_key}' to Verified: {why}"));
    let Some(table) = raw.find("\"requires_functions\"") else {
        return err("no requires_functions");
    };
    let key = format!("\"{binding_key}\"");
    let Some(key_at) = raw[table..].find(&key).map(|i| table + i) else {
        return err("binding not in requires_functions");
    };
    let Some(open) = raw[key_at..].find('{').map(|i| key_at + i) else {
        return err("binding has no object");
    };
    // Scan the binding's object for `"status"` at its own depth (not inside `trigger`).
    let (mut depth, mut at) = (0i32, open);
    let bytes = raw.as_bytes();
    let status_key = loop {
        match bytes.get(at) {
            None => return err("unterminated binding object"),
            Some(b'{') => depth += 1,
            Some(b'}') => {
                depth -= 1;
                if depth == 0 {
                    return err("binding has no status");
                }
            }
            Some(b'"') if depth == 1 && raw[at..].starts_with("\"status\"") => break at,
            _ => {}
        }
        at += 1;
    };
    let after_key = status_key + "\"status\"".len();
    let Some(q1) = raw[after_key..].find('"').map(|i| after_key + i) else {
        return err("status has no value");
    };
    let Some(q2) = raw[q1 + 1..].find('"').map(|i| q1 + 1 + i) else {
        return err("status value unterminated");
    };
    let value = &raw[q1 + 1..q2];
    if !matches!(value, "Candidate" | "Provisional") {
        return err(&format!("status is {value}, not Candidate or Provisional"));
    }
    let search = raw[table..=q2].to_string();
    let replace = format!("{}Verified\"", &raw[table..=q1]);
    Ok((search, replace))
}

/// Resolves a visible non-prohibited UI button/label center `[x, y]` in frame pixels by combining
/// [`crate::ocr_words::recognize_lines_tiled`] with high-contrast light control face OCR
/// ([`maelstrom_reflex::menu_controls::light_control_faces`]), failing closed on prohibited,
/// missing, or ambiguous labels. An exact read wins; otherwise a strict near-match
/// ([`near_label_center`]) covers one- or two-letter OCR misreads.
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
    lines.extend(face_lines(bgra, width, height));
    if let Ok(center) = crate::ocr_words::label_center(&lines, label) {
        return Ok(center);
    }
    let rereads = white_text_rereads(bgra, width, height, &lines);
    lines.extend(rereads);
    crate::ocr_words::label_center(&lines, label)
        .or_else(|e| near_label_center(&lines, label).ok_or(e))
}

/// Near-white pixels count as text ink: every channel at least this bright.
const WHITE_INK_MIN_CHANNEL: u8 = 200;

/// Re-reads each OCR line's area (padded by one line height) as white-text ink, black on
/// white, enlarged 3x. Bedrock draws its main buttons as white text on bright green, which
/// tiled OCR garbles: the P-35 death screen read "Respawn" as `RES"WN`. One line per re-read,
/// with the original line's bounds, so a match clicks where the garbled text was.
fn white_text_rereads(
    bgra: &[u8],
    width: u32,
    height: u32,
    lines: &[crate::ocr_words::OcrLine],
) -> Vec<crate::ocr_words::OcrLine> {
    let mut out = Vec::new();
    for line in lines.iter().filter(|l| !l.text.trim().is_empty()) {
        let [l, t, r, b] = line.bounds;
        let pad = b.saturating_sub(t).max(4);
        let (x0, y0) = (l.saturating_sub(pad), t.saturating_sub(pad));
        let (x1, y1) = ((r + pad).min(width), (b + pad).min(height));
        let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        if cw < 8 || ch < 8 || bgra.len() != (width as usize) * (height as usize) * 4 {
            continue;
        }
        let mut crop = Vec::with_capacity((cw * ch * 4) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * width + x) * 4) as usize;
                let v = if bgra[i].min(bgra[i + 1]).min(bgra[i + 2]) >= WHITE_INK_MIN_CHANNEL {
                    0
                } else {
                    255
                };
                crop.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let Ok((buf, ow, oh)) = crate::winrt_ocr::pad_and_scale_bgra_for_ocr(&crop, cw, ch, 16, 3)
        else {
            continue;
        };
        if let Ok(read) = crate::ocr_words::recognize_lines(&buf, ow, oh) {
            let text = read
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if !text.trim().is_empty() {
                out.push(crate::ocr_words::OcrLine {
                    text,
                    bounds: line.bounds,
                    words: Vec::new(),
                });
            }
        }
    }
    out
}

/// Light control-face high-contrast pass (ported into engine from retired menu_hop logic): each
/// light button face is cropped, its ink stretched to black on white, and read on its own. One
/// line per face, with the face's bounds.
fn face_lines(bgra: &[u8], width: u32, height: u32) -> Vec<crate::ocr_words::OcrLine> {
    let Ok(faces) =
        maelstrom_reflex::menu_controls::light_control_faces(bgra, width as usize, height as usize)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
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
        if let Ok(read) = crate::ocr_words::recognize_lines(&crop, cw as u32, ch as u32) {
            let text = read
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if !text.trim().is_empty() {
                out.push(crate::ocr_words::OcrLine {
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
    out
}

/// Edit distance between two strings, by character.
fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Lowercase characters with whitespace runs collapsed to one space.
fn norm_label(s: &str) -> Vec<char> {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .chars()
        .collect()
}

/// Whether any stretch of `text` is within one edit per 5 characters (at least one) of a keep-out
/// token. A misread keep-out word ("Quit Gamw") must stay keep-out once matching is fuzzy.
fn near_keep_out_text(text: &str) -> bool {
    let t = norm_label(text);
    PROHIBITED_MENU_TOKENS.iter().any(|tok| {
        let tok: Vec<char> = tok.chars().collect();
        let tol = (tok.len() / 5).max(1);
        (0..t.len()).any(|i| {
            (tok.len().saturating_sub(tol)..=tok.len() + tol)
                .any(|n| n > 0 && i + n <= t.len() && edit_distance(&t[i..i + n], &tok) <= tol)
        })
    })
}

/// Strict near-match for a menu label OCR misread by a letter or two. Live Bedrock pause menu
/// (P49, 2026-12-09) read "Save & auit", "fiesume Game" and "Browse fidd—ons!", so exact
/// matching found no button at all. Rules: the label has at least 6 characters; at most one
/// edit per 5 characters (case-insensitive, whitespace collapsed); a shorter line is not a prefix or
/// suffix of the label (that is a different real word: the P49 world list read a world card
/// as "World", a prefix of the "Worlds" tab; a letter dropped inside, as in "RESAWN" for "Respawn"
/// on the P-35 death screen, is a misread); every line within that bound
/// lies on one button (the tiled pass and the face pass may both read the same one; two
/// separate places are ambiguous); and no matching line is near a keep-out token. Anything else
/// is `None`, never a guess.
fn near_label_center(lines: &[crate::ocr_words::OcrLine], label: &str) -> Option<[u32; 2]> {
    let want = norm_label(label);
    if want.len() < 6 {
        return None;
    }
    let tolerance = want.len() / 5;
    let hits: Vec<&crate::ocr_words::OcrLine> = lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .filter(|l| {
            let got = norm_label(&l.text);
            let truncated =
                got.len() < want.len() && (want.starts_with(&got) || want.ends_with(&got));
            !truncated && edit_distance(&got, &want) <= tolerance
        })
        .collect();
    let first = hits.first()?;
    if hits
        .iter()
        .any(|l| is_prohibited_menu_label(&l.text) || near_keep_out_text(&l.text))
    {
        return None;
    }
    let center = |b: [u32; 4]| [b[0] + (b[2] - b[0]) / 2, b[1] + (b[3] - b[1]) / 2];
    let inside =
        |p: [u32; 2], b: [u32; 4]| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3];
    // One button: every hit's center lies inside the first hit's box or contains the first's.
    let c0 = center(first.bounds);
    if hits
        .iter()
        .any(|l| !inside(center(l.bounds), first.bounds) && !inside(c0, l.bounds))
    {
        return None;
    }
    // Prefer the tightest box (a text line over a whole button face): its center is the label.
    hits.iter()
        .min_by_key(|l| (l.bounds[2] - l.bounds[0]) * (l.bounds[3] - l.bounds[1]))
        .map(|l| center(l.bounds))
}

/// Resolves a safe menu button center with an optional vertical button `stack` layout-elimination
/// fallback (ported from `examples/menu_hop.rs`, `MC-MENU-HOP-20261207`), returning `(center_px, provenance)`.
pub fn resolve_menu_label_frame_center_with_stack(
    bgra: &[u8],
    width: u32,
    height: u32,
    label: &str,
    stack: &[String],
) -> Result<([u32; 2], &'static str), String> {
    if is_prohibited_menu_label(label) {
        return Err(format!(
            "menu label '{label}' is blocked by keep_out safety floor"
        ));
    }
    if let Ok(c) = resolve_menu_label_frame_center(bgra, width, height, label) {
        return Ok((c, "ocr"));
    }
    let lines = crate::ocr_words::recognize_lines_tiled(bgra, width, height)?;
    if let Some(c) = infer_menu_label_from_stack(&lines, label, stack) {
        return Ok((c, "layout-inferred"));
    }
    Err(format!(
        "menu label '{label}' not resolved by OCR or stack inference"
    ))
}

/// Infers the pixel center of an unread button `label` inside a known ordered vertical button
/// `stack` (e.g. `["Play", "Settings", "Marketplace"]`) when an adjacent neighbor button was read
/// and exactly one aligned unlabeled box sits in `label`'s expected slot (`MC-MENU-HOP-20261207`).
#[must_use]
pub fn infer_menu_label_from_stack(
    lines: &[crate::ocr_words::OcrLine],
    label: &str,
    stack: &[String],
) -> Option<[u32; 2]> {
    if is_prohibited_menu_label(label) {
        return None;
    }
    let idx = stack.iter().position(|s| s.eq_ignore_ascii_case(label))?;
    let mut candidates: [(i32, Option<usize>); 2] =
        [(1, idx.checked_add(1)), (-1, idx.checked_sub(1))];
    for (dir, maybe_n) in &mut candidates {
        let Some(n) = *maybe_n else {
            continue;
        };
        let Some(neighbour) = stack.get(n) else {
            continue;
        };
        let Some(anchor) = lines
            .iter()
            .find(|l| l.text.eq_ignore_ascii_case(neighbour))
        else {
            continue;
        };
        let [al, at, ar, ab] = anchor.bounds;
        let height = ab.saturating_sub(at);
        let hits: Vec<&crate::ocr_words::OcrLine> = lines
            .iter()
            .filter(|l| l.text.trim().is_empty())
            .filter(|l| {
                let [l0, t0, r0, b0] = l.bounds;
                let aligned = l0.abs_diff(al) <= 6 && r0.abs_diff(ar) <= 6;
                let adjacent = if *dir == 1 {
                    b0 <= at && (at - b0) <= height
                } else {
                    t0 >= ab && (t0 - ab) <= height
                };
                aligned && adjacent && (b0.saturating_sub(t0)).abs_diff(height) <= 6
            })
            .collect();
        if let [only] = hits.as_slice() {
            let [l, t, r, b] = only.bounds;
            return Some([l + (r - l) / 2, t + (b - t) / 2]);
        }
    }
    None
}

/// Judges a menu hop on the host's own post-click frame: returns the expected labels found, the
/// expected labels missing, and the "gone" labels still visible. Each label goes through the same
/// resolver that picked the click target, so "gone" means the strongest reader could not find
/// it. A keep-out label cannot be read here, so it fails closed: missing if expected, still
/// visible if it should be gone.
pub fn judge_menu_hop_frame(
    bgra: &[u8],
    width: u32,
    height: u32,
    expect_labels: &[String],
    gone_labels: &[String],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let visible = |label: &str| {
        !is_prohibited_menu_label(label)
            && resolve_menu_label_frame_center(bgra, width, height, label).is_ok()
    };
    let (seen, missing): (Vec<String>, Vec<String>) =
        expect_labels.iter().cloned().partition(|l| visible(l));
    let still = gone_labels
        .iter()
        .filter(|l| is_prohibited_menu_label(l) || visible(l))
        .cloned()
        .collect();
    (seen, missing, still)
}

/// Verifies a menu transition from post-click OCR `labels_after`, requiring at least one positive
/// (`expect_labels`) or negative (`gone_labels`) assertion, every expected label present, and every
/// gone label absent (`MC-MENU-HOP-20261207`).
#[must_use]
pub fn verify_menu_hop_labels(
    labels_after: &[String],
    expect_labels: &[String],
    gone_labels: &[String],
) -> bool {
    if expect_labels.is_empty() && gone_labels.is_empty() {
        return false;
    }
    let seen = |want: &str| labels_after.iter().any(|x| x.eq_ignore_ascii_case(want));
    expect_labels.iter().all(|l| seen(l)) && gone_labels.iter().all(|l| !seen(l))
}

/// Computes mean absolute grayscale delta across the universal bottom-center hotbar band
/// (`y in 91%..100%`, `x in 33%..67%`), ported from retired `examples/key_probe.rs` so keyboard
/// encoding probes run strictly inside `RustJobDeckHost`.
pub fn hotbar_selection_diff_bgra(
    before_bgra: &[u8],
    after_bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<f64, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| String::from("frame overflow"))?;
    if width < 6 || height < 12 || before_bgra.len() != expected || after_bgra.len() != expected {
        return Err(String::from("invalid bgra dimensions for hotbar diff"));
    }
    let (mut s, mut n) = (0u64, 0u64);
    for y in (height * 91 / 100)..height {
        for x in (width / 3)..(width * 2 / 3) {
            let i = ((y * width + x) * 4) as usize;
            let ga = (u32::from(before_bgra[i])
                + u32::from(before_bgra[i + 1]) * 2
                + u32::from(before_bgra[i + 2]))
                / 4;
            let gb = (u32::from(after_bgra[i])
                + u32::from(after_bgra[i + 1]) * 2
                + u32::from(after_bgra[i + 2]))
                / 4;
            s += u64::from(ga.abs_diff(gb));
            n += 1;
        }
    }
    Ok(s as f64 / (n.max(1) as f64))
}

/// Summary comparing box-window [`crate::visual_invariant::invariant_mask`] against constant-memory
/// running-alpha stacked exposure (ported from retired `examples/exposure_experiment.rs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackedInvariantReport {
    /// Frame count evaluated (`>= 2`).
    pub frame_count: usize,
    /// Changed permille from exact box-window `invariant_mask`.
    pub box_changed_permille: u16,
    /// Whether box-window motion exceeded the conclusive background-change floor.
    pub box_conclusive: bool,
    /// Count of `GRID × GRID` cells classified as stable UI by running-alpha stacked blend.
    pub stacked_stable_cells: usize,
    /// Count of `GRID × GRID` cells classified as stable UI by exact box-window `invariant_mask`.
    pub box_stable_cells: usize,
}

/// Evaluates both exact box-window [`crate::visual_invariant::invariant_mask`] and constant-memory
/// running-alpha stacked cell stability over a burst of BGRA frames (`MC-EXPOSURE-20261207`).
pub fn evaluate_stacked_invariant_exposure(
    frames: &[&[u8]],
    width: u32,
    height: u32,
    alpha: f64,
) -> Result<StackedInvariantReport, String> {
    use crate::visual_invariant::{invariant_mask, GRID, STABLE_RANGE_MAX};
    let mask = invariant_mask(frames, width, height)?;
    let (w, h) = (width as usize, height as usize);
    let blend = alpha.clamp(0.02, 0.95);

    let cell_luma = |bgra: &[u8]| -> Vec<f64> {
        let mut sum = vec![0.0_f64; GRID * GRID];
        let mut cnt = vec![0.0_f64; GRID * GRID];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let l = 0.114 * f64::from(bgra[i])
                    + 0.587 * f64::from(bgra[i + 1])
                    + 0.299 * f64::from(bgra[i + 2]);
                let c = (y * GRID / h) * GRID + (x * GRID / w);
                sum[c] += l;
                cnt[c] += 1.0;
            }
        }
        sum.iter().zip(&cnt).map(|(s, k)| s / k.max(1.0)).collect()
    };

    let mut mean = cell_luma(frames[0]);
    let mut dev = vec![0.0_f64; GRID * GRID];
    for f in &frames[1..] {
        let cur = cell_luma(f);
        for c in 0..(GRID * GRID) {
            let d = (cur[c] - mean[c]).abs();
            mean[c] += blend * (cur[c] - mean[c]);
            dev[c] = (1.0 - blend) * dev[c] + blend * d;
        }
    }
    let thresh = f64::from(STABLE_RANGE_MAX) * 0.35;
    let stacked_stable_cells = dev.iter().filter(|&&d| d <= thresh).count();
    let box_stable_cells = mask
        .ascii()
        .iter()
        .map(|row| row.chars().filter(|&ch| ch == '#').count())
        .sum();

    Ok(StackedInvariantReport {
        frame_count: frames.len(),
        box_changed_permille: mask.changed_permille,
        box_conclusive: mask.conclusive(),
        stacked_stable_cells,
        box_stable_cells,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live P-48 W pulse (225 -> 226 in about 450 ms) passes; no motion, a missing read,
    /// and the respawn misread's impossible climb all fail.

    /// The live superflat jump: Y -60 -> -59 passes; standing still, walking flat, a fall or a
    /// missing read do not.

    /// Sky over grass: the horizon is found where it is drawn, follows it when the view
    /// pitches, and a view of only sky has none (inconclusive, not a failure).
    #[test]
    fn horizon_is_found_and_tracked_and_absent_in_plain_sky() {
        let (w, h) = (200u32, 100u32);
        let frame = |horizon: u32| {
            let mut f = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    // Sky (pale blue) above, grass (green) below, with a little texture.
                    let px = if y < horizon {
                        [240, 220, 190, 255]
                    } else {
                        [60, 170 + ((x ^ y) & 15) as u8, 90, 255]
                    };
                    f[i..i + 4].copy_from_slice(&px);
                }
            }
            f
        };
        assert_eq!(horizon_row_bgra(&frame(50), w, h), Some(50));
        assert_eq!(horizon_row_bgra(&frame(80), w, h), Some(80));
        assert_eq!(horizon_row_bgra(&frame(200), w, h), None, "all sky");
        let up = grade_visual_trial(
            VisualTrialGraderKind::HorizonShift,
            &frame(50),
            &frame(80),
            w,
            h,
        )
        .unwrap();
        assert!(up.passed && !up.inconclusive, "{}", up.detail);
        assert_eq!(up.primary_metric, 30.0);
        let sky = grade_visual_trial(
            VisualTrialGraderKind::HorizonShift,
            &frame(50),
            &frame(200),
            w,
            h,
        )
        .unwrap();
        assert!(!sky.passed && sky.inconclusive);
    }
    #[test]
    fn position_rose_needs_y_to_rise_a_block() {
        let rose = |a, b| grade_position(VisualTrialGraderKind::PositionRose, a, b, 350);
        assert!(rose(Some([0, -60, 2]), Some([0, -59, 2])).passed);
        assert!(!rose(Some([0, -60, 2]), Some([0, -60, 2])).passed);
        assert!(!rose(Some([0, -60, 2]), Some([1, -60, 2])).passed);
        assert!(!rose(Some([0, -59, 2]), Some([0, -60, 2])).passed);
        assert!(!rose(None, Some([0, -59, 2])).passed);
        // A 30-block "rise" in 350 ms is a misread.
        assert!(!rose(Some([0, -60, 2]), Some([0, -30, 2])).passed);
        assert_eq!(
            VisualTrialGraderKind::parse_str("position_rose"),
            Ok(VisualTrialGraderKind::PositionRose)
        );
        assert!(VisualTrialGraderKind::PositionRose.is_position_graded());
    }
    #[test]
    fn position_moved_needs_two_reads_real_motion_and_a_possible_speed() {
        let pass = grade_position_moved(Some([225, 112, -46]), Some([226, 112, -46]), 450);
        assert!(pass.passed, "{}", pass.detail);
        assert_eq!(pass.primary_metric, 1.0);
        assert!(!grade_position_moved(Some([225, 112, -46]), Some([225, 112, -46]), 450).passed);
        assert!(!grade_position_moved(None, Some([226, 112, -46]), 450).passed);
        assert!(!grade_position_moved(Some([225, 112, -46]), None, 450).passed);
        let fast = grade_position_moved(Some([225, 18, -54]), Some([226, 108, -54]), 450);
        assert!(!fast.passed);
        assert!(fast.detail.contains("suspect: rose 90"), "{}", fast.detail);
        assert!(grade_visual_trial(VisualTrialGraderKind::PositionMoved, &[], &[], 0, 0).is_err());
        assert_eq!(
            VisualTrialGraderKind::parse_str("position_moved"),
            Ok(VisualTrialGraderKind::PositionMoved)
        );
    }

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

        // Lifted menu-stack inference, hop verification, hotbar diff, and stacked invariant checks.
        let lines = vec![
            crate::ocr_words::OcrLine {
                text: String::new(),
                bounds: [100, 100, 220, 130],
                words: Vec::new(),
            },
            crate::ocr_words::OcrLine {
                text: "Settings".into(),
                bounds: [100, 140, 220, 170],
                words: Vec::new(),
            },
        ];
        let stack = vec!["Play".into(), "Settings".into(), "Marketplace".into()];
        assert_eq!(
            infer_menu_label_from_stack(&lines, "Play", &stack),
            Some([160, 115])
        );
        assert!(verify_menu_hop_labels(
            &["Worlds".into()],
            &["Worlds".into()],
            &["Play".into()]
        ));

        let f0 = vec![40u8; 64 * 64 * 4];
        let mut f1 = f0.clone();
        for px in &mut f1[(59 * 64 * 4)..(64 * 64 * 4)] {
            *px = 220;
        }
        assert!(hotbar_selection_diff_bgra(&f0, &f1, 64, 64).unwrap() > 15.0);
        let exp = evaluate_stacked_invariant_exposure(&[&f0, &f1], 64, 64, 0.4).unwrap();
        assert_eq!(exp.frame_count, 2);
    }

    #[test]
    fn a_promotion_patches_only_its_own_binding_in_a_manifest_with_many_candidates() {
        // Shaped like games/minecraft/manifest.json: several Candidates, and the same keys
        // again under skeleton_slots.
        let raw = r#"{
  "game_id": "minecraft",
  "requires_functions": {
    "Jump": { "trigger": { "Key": 32 }, "revision": 1, "status": "Candidate" },
    "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Candidate" },
    "Sneak": { "trigger": { "Key": 17 }, "revision": 1, "status": "Verified" }
  },
  "skeleton_slots": {
    "MoveForward": { "status": "Candidate" }
  }
}"#;
        let (search, replace) = promotion_hunk(raw, "MoveForward").expect("hunk");
        assert_eq!(
            raw.matches(&search).count(),
            1,
            "search block must be unique"
        );
        let patched: serde_json::Value =
            serde_json::from_str(&raw.replacen(&search, &replace, 1)).expect("still JSON");
        let rf = &patched["requires_functions"];
        assert_eq!(rf["MoveForward"]["status"], "Verified");
        assert_eq!(
            rf["Jump"]["status"], "Candidate",
            "other bindings untouched"
        );
        assert_eq!(
            patched["skeleton_slots"]["MoveForward"]["status"],
            "Candidate"
        );
        // Already Verified, missing, or no manifest table: refused, never a blind patch.
        assert!(promotion_hunk(raw, "Sneak").is_err());
        assert!(promotion_hunk(raw, "Attack").is_err());
        assert!(promotion_hunk("{}", "Jump").is_err());

        // Through the ledger: three Calibrate passes stage that patch; with no manifest text
        // the promotion is receipted with the reason and no patch.
        let tmp = tempfile::tempdir().expect("tempdir");
        let manifest = AdapterManifest::from_json(
            r#"{ "schema_version": 1, "game_id": "minecraft", "pack_revision": "0.2.0",
                 "requires_functions": { "Jump": { "trigger": { "Key": 32 }, "revision": 1,
                 "status": "Candidate", "provenance": "ManualSeed" } } }"#,
        )
        .expect("manifest");
        let mut ledger = HostCalibrationLedger::default();
        let mut last = None;
        for i in 0..3 {
            last = Some(
                ledger
                    .record_trial_outcome(
                        tmp.path(),
                        &manifest,
                        None,
                        "jump",
                        "Jump",
                        BindingStatus::Candidate,
                        OnboardPermissionMode::Calibrate,
                        true,
                        true,
                        "apex",
                        1.0,
                        5,
                        i,
                    )
                    .expect("receipt"),
            );
        }
        let last = last.expect("three receipts");
        assert!(last.promoted_to_verified);
        assert!(last.promotion_patch_id.is_none());
        assert!(last.promotion_patch_error.is_some());
    }

    /// Diagnostic, run by hand: prints what OCR and the light-face detector see on a saved frame.
    /// `MAELSTROM_MENU_FRAME=<path.bgra> MAELSTROM_MENU_WH=2560x1380 cargo test -p maelstrom-platform
    /// --lib menu_frame_diagnostic -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn menu_frame_diagnostic() {
        let path = std::env::var("MAELSTROM_MENU_FRAME").expect("MAELSTROM_MENU_FRAME");
        let wh = std::env::var("MAELSTROM_MENU_WH").expect("MAELSTROM_MENU_WH");
        let (w, h) = wh.split_once('x').expect("WxH");
        let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
        let bgra = std::fs::read(path).unwrap();
        for l in crate::ocr_words::recognize_lines_tiled(&bgra, w, h).unwrap() {
            println!("ocr {:?} {:?}", l.text, l.bounds);
        }
        for f in maelstrom_reflex::menu_controls::light_control_faces(&bgra, w as usize, h as usize)
            .unwrap()
        {
            println!("face l{} t{} r{} b{}", f.left, f.top, f.right, f.bottom);
        }
        let mut all = crate::ocr_words::recognize_lines_tiled(&bgra, w, h).unwrap();
        all.extend(face_lines(&bgra, w, h));
        for l in white_text_rereads(&bgra, w, h, &all) {
            println!("reread {:?} {:?}", l.text, l.bounds);
        }
        for l in &all {
            println!(
                "all {:?} {:?} keep_out_near={}",
                l.text,
                l.bounds,
                near_keep_out_text(&l.text)
            );
        }
        for label in std::env::var("MAELSTROM_MENU_LABELS")
            .unwrap_or_default()
            .split('|')
            .filter(|s| !s.is_empty())
        {
            println!(
                "resolve {label:?} -> {:?}",
                resolve_menu_label_frame_center(&bgra, w, h, label)
            );
        }
    }

    #[test]
    fn near_label_matches_one_or_two_letter_misreads_only_when_unique_and_safe() {
        let line = |t: &str, y: u32| crate::ocr_words::OcrLine {
            text: t.into(),
            bounds: [600, y, 800, y + 20],
            words: Vec::new(),
        };
        // What OCR read on the live Bedrock pause menu (P49, 2026-12-09).
        let pause = [
            line("fiesume Game", 603),
            line("Settings", 696),
            line("Browse fidd—ons!", 781),
            line("Save & auit", 876),
        ];
        assert_eq!(near_label_center(&pause, "Save & Quit"), Some([700, 886]));
        assert_eq!(near_label_center(&pause, "Resume Game"), Some([700, 613]));
        // Three edits at a tolerance of three still match.
        assert_eq!(
            near_label_center(&pause, "Browse Add-ons!"),
            Some([700, 791])
        );
        // A label nothing on screen is near.
        assert_eq!(near_label_center(&pause, "Dressing Room"), None);
        // A letter dropped inside the word is a misread, not a different word.
        assert_eq!(
            near_label_center(&[line("RESAWN", 1018)], "Respawn"),
            Some([700, 1028])
        );
        // A shorter line is never a misread: a world card read as "World" is not the "Worlds" tab.
        assert_eq!(near_label_center(&[line("World", 564)], "Worlds"), None);
        // Short labels never fuzzy-match: "Play" must be read exactly.
        assert_eq!(near_label_center(&[line("Pley", 10)], "Play"), None);
        // Two candidates within tolerance: ambiguous, so none.
        let two = [line("Save & auit", 10), line("Save & Ouit", 50)];
        assert_eq!(near_label_center(&two, "Save & Quit"), None);
        // A line whose own text is keep-out is never a match.
        assert_eq!(
            near_label_center(&[line("Quit Gamw", 10)], "Quit Games"),
            None
        );
    }

    #[test]
    fn judge_menu_hop_fails_closed_on_a_blank_frame_and_keep_out_labels() {
        // A blank frame shows nothing: an expected label is missing, an ordinary "gone" label
        // is gone, and a keep-out label can never be confirmed gone.
        let (w, h) = (320u32, 160u32);
        let blank = vec![255u8; (w * h * 4) as usize];
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (seen, missing, still) =
            judge_menu_hop_frame(&blank, w, h, &s(&["Worlds"]), &s(&["Play", "Quit Game"]));
        assert!(seen.is_empty());
        assert_eq!(missing, s(&["Worlds"]));
        assert_eq!(still, s(&["Quit Game"]));
    }

    #[test]
    fn graders_fail_on_no_motion_and_pass_on_measured_motion() {
        let (w, h) = (160u32, 120u32);
        // Deterministic texture so phase correlation has something to lock on.
        let texture = |shift: u32| -> Vec<u8> {
            let mut f = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let sx = x + shift;
                    let v = ((sx.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 7) as u8;
                    let i = ((y * w + x) * 4) as usize;
                    f[i..i + 4].copy_from_slice(&[v, v / 2, 255 - v, 255]);
                }
            }
            f
        };
        let (a, b) = (texture(0), texture(6));
        let grade = |k, x: &[u8], y: &[u8]| grade_visual_trial(k, x, y, w, h).expect("grade");
        use VisualTrialGraderKind as K;
        assert!(
            !grade(K::AnyFrameChange, &a, &a).passed,
            "no change must fail"
        );
        assert!(grade(K::AnyFrameChange, &a, &b).passed);
        assert!(
            !grade(K::PhaseShiftNonzero, &a, &a).passed,
            "a still frame is no look"
        );
        // A still textured frame is a confident "no turn", so a dead look binding still fails;
        assert!(!grade(K::PhaseShiftNonzero, &a, &a).inconclusive);
        // and a flat grey frame (nothing to match) is refused, so it is not counted either.
        let flat = vec![128u8; a.len()];
        assert!(grade_visual_trial(K::PhaseShiftNonzero, &flat, &flat, w, h).is_err());
        assert!(grade(K::PhaseShiftReturnOrigin, &a, &a).passed);
        let moved = grade(K::PhaseShiftNonzero, &a, &b);
        assert!(moved.passed, "{}", moved.detail);
        assert!(grade_visual_trial(K::AnyFrameChange, &a, &b[..16], w, h).is_err());
        assert!(K::parse_str("made_up").is_err());
    }
}

/// Smallest horizon movement graded as a pitch change: 8 px is about 0.4 degree at the
/// 2560x1380 client's measured ~1,170 px focal length, well above the row estimate's jitter.
pub const HORIZON_MIN_SHIFT_PX: f64 = 8.0;

/// Row where the view changes from sky to ground, or `None` when there is no clear boundary
/// (only sky, only ground, or a screen over the view).
///
/// Scores each row by mean green minus mean blue over the middle 40% of the width (clear of
/// the coordinate text on the left and the hand at the bottom right): sky and clouds score
/// zero or below, grass and most terrain above. The horizon is the split that maximises the
/// mean score below minus the mean score above, accepted when that contrast is at least 15
/// and each side holds at least 3% of the scanned rows. The title bar (top 4%) and the hotbar
/// (bottom 8%) are skipped.
pub fn horizon_row_bgra(bgra: &[u8], width: u32, height: u32) -> Option<u32> {
    let (w, h) = (width as usize, height as usize);
    if w < 16 || h < 16 || bgra.len() < w * h * 4 {
        return None;
    }
    let (x0, x1) = (w * 3 / 10, w * 7 / 10);
    let (y0, y1) = (h * 4 / 100, h * 92 / 100);
    let scores: Vec<f64> = (y0..y1)
        .map(|y| {
            let row = &bgra[(y * w + x0) * 4..(y * w + x1) * 4];
            let (mut g, mut b, mut n) = (0u64, 0u64, 0u64);
            for px in row.chunks_exact(4).step_by(4) {
                b += u64::from(px[0]);
                g += u64::from(px[1]);
                n += 1;
            }
            (g as f64 - b as f64) / n.max(1) as f64
        })
        .collect();
    let total: f64 = scores.iter().sum();
    let min_side = (scores.len() * 3 / 100).max(1);
    let (mut above, mut best) = (0.0f64, None::<(usize, f64)>);
    for (i, s) in scores.iter().enumerate() {
        if i >= min_side && scores.len() - i >= min_side {
            let contrast = (total - above) / (scores.len() - i) as f64 - above / i as f64;
            if best.is_none_or(|(_, c)| contrast > c) {
                best = Some((i, contrast));
            }
        }
        above += s;
    }
    best.filter(|&(_, c)| c >= 15.0)
        .map(|(i, _)| (y0 + i) as u32)
}

/// Tiles across the quarter-scale grey image [`scene_diff_bgra`] compares: 26 makes a tile 24 px
/// there (96 px on a 2560-wide client), about the size of a sheep a few blocks away.
const SCENE_TILES_ACROSS: usize = 26;
/// Mean absolute grey difference above which a tile changed between two frames.
pub const SCENE_TILE_CHANGED_MAD: f64 = 6.0;
/// Grey standard deviation from which a tile holds enough detail to show a camera shift.
const SCENE_TILE_TEXTURED_STD: f64 = 4.0;
/// Share of detailed background tiles that must match for the camera to count as back where
/// it started.
pub const SCENE_RETURN_MATCH_SHARE: f64 = 0.75;

/// A region of the view that changed while the camera stood (or came back) still: an
/// animal, mob, villager, other player or anything else that moved. Pixels are client pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneMover {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// Changed tiles in the region.
    pub tiles: u32,
    /// Mean grey difference over those tiles.
    pub mad: f64,
}

/// Background-versus-movers comparison of two frames taken from the same camera pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneDiff {
    /// Detailed tiles outside the HUD (the ones that can show a camera shift).
    pub textured_tiles: u32,
    /// Detailed tiles that did not change.
    pub matched_tiles: u32,
    /// Changed regions, largest first; empty when the whole scene moved (camera not back).
    pub movers: Vec<SceneMover>,
}

impl SceneDiff {
    /// The background matched: enough detail, and most of it unchanged.
    pub fn camera_returned(&self) -> bool {
        self.textured_tiles >= 12
            && f64::from(self.matched_tiles)
                >= SCENE_RETURN_MATCH_SHARE * f64::from(self.textured_tiles)
    }
}

/// Compares `before` and `after` tile by tile on a quarter-scale grey image, skipping the
/// HUD (title bar, coordinate text top left, hotbar, hand bottom right). Unchanged detailed
/// tiles are the background; changed tiles are grouped (4-connected) into [`SceneMover`]s,
/// so something moving through the view is reported, not mistaken for the camera.
/// `None` on a size mismatch.
pub fn scene_diff_bgra(before: &[u8], after: &[u8], width: u32, height: u32) -> Option<SceneDiff> {
    let (w, h) = (width as usize, height as usize);
    if w < 64 || h < 64 || before.len() < w * h * 4 || after.len() < w * h * 4 {
        return None;
    }
    let (gw, gh) = (w / 4, h / 4);
    let grey = |img: &[u8]| -> Vec<f32> {
        let mut g = vec![0f32; gw * gh];
        for (gy, row) in g.chunks_exact_mut(gw).enumerate() {
            for (gx, v) in row.iter_mut().enumerate() {
                let i = ((gy * 4 + 2) * w + gx * 4 + 2) * 4;
                *v = 0.114 * f32::from(img[i])
                    + 0.587 * f32::from(img[i + 1])
                    + 0.299 * f32::from(img[i + 2]);
            }
        }
        g
    };
    let (a, b) = (grey(before), grey(after));
    let tile = (gw / SCENE_TILES_ACROSS).clamp(4, 64);
    let (tw, th) = (gw / tile, gh / tile);
    let hud = |tx: usize, ty: usize| {
        let (fx, fy) = ((tx as f64 + 0.5) / tw as f64, (ty as f64 + 0.5) / th as f64);
        fy < 0.05 || fy > 0.90 || (fx < 0.25 && fy < 0.20) || (fx > 0.65 && fy > 0.75)
    };
    let mut changed = vec![None::<f64>; tw * th];
    let (mut textured, mut matched) = (0u32, 0u32);
    for ty in 0..th {
        for tx in 0..tw {
            if hud(tx, ty) {
                continue;
            }
            let (mut sum, mut sq, mut diff) = (0f64, 0f64, 0f64);
            for y in ty * tile..(ty + 1) * tile {
                for x in tx * tile..(tx + 1) * tile {
                    let (p, q) = (f64::from(a[y * gw + x]), f64::from(b[y * gw + x]));
                    sum += p;
                    sq += p * p;
                    diff += (p - q).abs();
                }
            }
            let n = (tile * tile) as f64;
            let std = (sq / n - (sum / n).powi(2)).max(0.0).sqrt();
            let mad = diff / n;
            let is_changed = mad > SCENE_TILE_CHANGED_MAD;
            if std >= SCENE_TILE_TEXTURED_STD {
                textured += 1;
                if !is_changed {
                    matched += 1;
                }
            }
            if is_changed {
                changed[ty * tw + tx] = Some(mad);
            }
        }
    }
    let mut diff = SceneDiff {
        textured_tiles: textured,
        matched_tiles: matched,
        movers: Vec::new(),
    };
    if !diff.camera_returned() {
        return Some(diff);
    }
    // Group changed tiles into regions (4-connected flood fill).
    let mut seen = vec![false; tw * th];
    for start in 0..tw * th {
        if seen[start] || changed[start].is_none() {
            continue;
        }
        let (mut stack, mut tiles, mut mad_sum) = (vec![start], 0u32, 0f64);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (tx, ty) = (i % tw, i / tw);
            tiles += 1;
            mad_sum += changed[i].unwrap_or(0.0);
            (x0, y0, x1, y1) = (x0.min(tx), y0.min(ty), x1.max(tx), y1.max(ty));
            let mut push = |j: usize| {
                if !seen[j] && changed[j].is_some() {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if tx > 0 {
                push(i - 1);
            }
            if tx + 1 < tw {
                push(i + 1);
            }
            if ty > 0 {
                push(i - tw);
            }
            if ty + 1 < th {
                push(i + tw);
            }
        }
        let px = (tile * 4) as u32;
        diff.movers.push(SceneMover {
            x: x0 as u32 * px,
            y: y0 as u32 * px,
            w: (x1 - x0 + 1) as u32 * px,
            h: (y1 - y0 + 1) as u32 * px,
            tiles,
            mad: mad_sum / f64::from(tiles),
        });
    }
    diff.movers.sort_by(|p, q| q.tiles.cmp(&p.tiles));
    Some(diff)
}

#[cfg(test)]
mod scene_diff_tests {
    use super::*;

    fn textured(w: u32, h: u32, shift: u32) -> Vec<u8> {
        let mut f = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v =
                    (((x + shift).wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 9) as u8;
                let i = ((y * w + x) * 4) as usize;
                f[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        f
    }

    /// An animal-sized patch changing on a still background: the camera counts as back and
    /// the patch is reported where it is. A shifted camera matches nothing and reports no
    /// movers (the whole view moved).
    #[test]
    fn a_mover_on_a_still_background_is_reported_and_a_moved_camera_is_not_back() {
        let (w, h) = (1280u32, 720u32);
        let before = textured(w, h, 0);
        let mut after = before.clone();
        for y in 300..420u32 {
            for x in 600..760u32 {
                let i = ((y * w + x) * 4) as usize;
                after[i..i + 3].copy_from_slice(&[200, 120, 60]);
            }
        }
        let d = scene_diff_bgra(&before, &after, w, h).unwrap();
        assert!(d.camera_returned(), "{d:?}");
        assert_eq!(d.movers.len(), 1, "{d:?}");
        let m = &d.movers[0];
        assert!(
            m.x <= 600 && m.x + m.w >= 760 && m.y <= 300 && m.y + m.h >= 420,
            "{m:?}"
        );
        let v = grade_visual_trial(
            VisualTrialGraderKind::PhaseShiftReturnOrigin,
            &before,
            &after,
            w,
            h,
        )
        .unwrap();
        assert!(v.passed && v.observed_movers.len() == 1, "{}", v.detail);
        let shifted = scene_diff_bgra(&before, &textured(w, h, 9), w, h).unwrap();
        assert!(
            !shifted.camera_returned() && shifted.movers.is_empty(),
            "{shifted:?}"
        );
    }
}

#[cfg(test)]
mod scene_diff_diagnostic {
    /// Runs [`super::scene_diff_bgra`] on saved frame pairs:
    /// `MAELSTROM_SCENE_PAIRS="before.bgra=after.bgra|..."`, `MAELSTROM_SCENE_WH=2560x1380`.
    #[test]
    #[ignore = "diagnostic over saved live frames"]
    fn scene_diff_diagnostic() {
        let Ok(pairs) = std::env::var("MAELSTROM_SCENE_PAIRS") else {
            return;
        };
        let wh = std::env::var("MAELSTROM_SCENE_WH").unwrap_or_else(|_| "2560x1380".into());
        let (w, h) = wh.split_once('x').unwrap();
        let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
        for pair in pairs.split('|') {
            let (a, b) = pair.split_once('=').unwrap();
            let d = super::scene_diff_bgra(
                &std::fs::read(a).unwrap(),
                &std::fs::read(b).unwrap(),
                w,
                h,
            )
            .unwrap();
            println!(
                "{a}\n  textured {} matched {} returned {} movers {:?}",
                d.textured_tiles,
                d.matched_tiles,
                d.camera_returned(),
                d.movers
            );
        }
    }
}

/// Margin around the crosshair, as a share of frame width, within which a creature counts as
/// on it: 1.5% is 38 px on a 2560 client, a little under half a block at four blocks away.
const CROSSHAIR_MARGIN_SHARE: f64 = 0.015;
/// Redness rise (mean red minus mean of green and blue) of a creature's region read as the
/// hit flash: Minecraft tints a hurt mob red for about half a second.
const HIT_FLASH_REDNESS_RISE: f64 = 12.0;
/// Centre movement, as a share of frame width, read as knockback.
const HIT_KNOCKBACK_SHARE: f64 = 0.03;

/// Mean red minus mean of green and blue over a box.
fn redness(bgra: &[u8], width: u32, b: &crate::entity_sight::EntityBlob) -> f64 {
    let (mut sum, mut n) = (0f64, 0f64);
    for y in (b.y..b.y + b.h).step_by(2) {
        for x in (b.x..b.x + b.w).step_by(2) {
            let i = ((y * width + x) * 4) as usize;
            if let Some(px) = bgra.get(i..i + 3) {
                sum += f64::from(px[2]) - (f64::from(px[0]) + f64::from(px[1])) / 2.0;
                n += 1.0;
            }
        }
    }
    sum / n.max(1.0)
}

/// [`VisualTrialGraderKind::EntityCentred`] and [`VisualTrialGraderKind::HitReaction`].
fn grade_entity_trial(
    grader: VisualTrialGraderKind,
    before: &[u8],
    after: &[u8],
    width: u32,
    height: u32,
) -> VisualGradeVerdict {
    use crate::entity_sight as es;
    let (chx, chy) = es::crosshair(width, height, es::DEFAULT_TITLE_PX);
    let margin = f64::from(width) * CROSSHAIR_MARGIN_SHARE;
    let on_crosshair = |b: &es::EntityBlob| {
        chx >= f64::from(b.x) - margin
            && chx <= f64::from(b.x + b.w) + margin
            && chy >= f64::from(b.y) - margin
            && chy <= f64::from(b.y + b.h) + margin
    };
    let seen = |f: &[u8]| es::entity_blobs_bgra(f, width, height, es::BackgroundModel::Superflat);
    let horizon = |f: &[u8]| horizon_row_bgra(f, width, height).is_some();
    let verdict = |passed, detail, metric, inconclusive| VisualGradeVerdict {
        passed,
        grader,
        detail,
        primary_metric: metric,
        inconclusive,
        observed_movers: Vec::new(),
    };
    let after_blobs = seen(after);
    if grader == VisualTrialGraderKind::EntityCentred {
        let nearest = after_blobs
            .iter()
            .map(|b| ((b.cx - chx).hypot(b.cy - chy), on_crosshair(b), *b))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        return match nearest {
            Some((d, on, b)) => verdict(
                on,
                format!(
                    "nearest thing {}x{} at {},{}: centre {d:.0} px from the crosshair, {}",
                    b.w,
                    b.h,
                    b.x,
                    b.y,
                    if on { "on it" } else { "off it" }
                ),
                d,
                false,
            ),
            None => verdict(
                false,
                "nothing in view after the look".into(),
                0.0,
                !horizon(after),
            ),
        };
    }
    // HitReaction: the creature on the crosshair before the click.
    let Some(target) = seen(before).into_iter().find(|b| on_crosshair(b)) else {
        return verdict(
            false,
            "nothing on the crosshair before the hit".into(),
            0.0,
            true,
        );
    };
    let red_before = redness(before, width, &target);
    let same = after_blobs.iter().min_by(|a, b| {
        let d = |e: &es::EntityBlob| (e.cx - target.cx).hypot(e.cy - target.cy);
        d(a).total_cmp(&d(b))
    });
    let (passed, detail, metric) = match same {
        None => (true, "target gone after the hit".to_string(), 0.0),
        Some(b) => {
            let moved = (b.cx - target.cx).hypot(b.cy - target.cy);
            let red_rise = redness(after, width, b) - red_before;
            let knocked = moved >= f64::from(width) * HIT_KNOCKBACK_SHARE;
            let flashed = red_rise >= HIT_FLASH_REDNESS_RISE;
            (
                knocked || flashed,
                format!(
                    "target {}x{} at {},{}: moved {moved:.0} px, redness {red_rise:+.1}{}{}",
                    target.w,
                    target.h,
                    target.x,
                    target.y,
                    if knocked { ", knocked back" } else { "" },
                    if flashed { ", hit flash" } else { "" }
                ),
                red_rise,
            )
        }
    };
    verdict(passed, detail, metric, false)
}
