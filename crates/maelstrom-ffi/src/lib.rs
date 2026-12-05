//! `maelstrom-ffi`: C-ABI bridge exposing `PlatformRuntimeRunner` & `CliSessionExecutor`
//! to the C# `ProjectMaelstrom` host (`IGameAdapter` / `IGamePerceptionProvider`).

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::Arc;

use maelstrom_core::decision_record::DecisionRecord;
use maelstrom_core::dispatch_supervisor::OperatingMode;
use maelstrom_core::knowledge_index::KnowledgeRevisionIndex;
use maelstrom_core::maelstrom_vm::{
    DirectionField, DirectionInfluence, DualChannelVoter, EpisodeRecord, MovementProfile,
};
use maelstrom_core::normalized_interaction::{InteractionViewport, NormalizedInteractionScaler};
use maelstrom_platform::cli_session::CliSessionExecutor;
use maelstrom_platform::focus_supervisor::{FocusSupervisor, FocusSupervisorConfig};
use maelstrom_platform::platform_runner::{
    MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig, PlatformRuntimeRunner,
};
use maelstrom_platform::safe_input_actuator::{
    FailSafeInputActuator, RawInputBackend, SafeActuatorConfig,
};
use maelstrom_platform::PlatformError;
#[cfg(windows)]
use maelstrom_platform::{WgcOrGdiScreenCapturer, WinWindowTracker, WindowsFocusController};
use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
use maelstrom_w101::combat_deck_builder::{CombatDeckBuilder, SpellInventoryEntry};
use maelstrom_w101::combat_turn_evaluator::{
    CombatCardCandidate, CombatPips, CombatTurnEvaluator, CombatantState, MagicSchool,
};
use maelstrom_w101::deck_profile_manager::DeckCardEntry;
use maelstrom_w101::intent_decomposer::{IntentDecomposer, SpellActivityMode, WizardProfile};

struct FfiNoopBackend;
impl RawInputBackend for FfiNoopBackend {
    fn post_key_down(&self, _hwnd: u64, _key_code: u32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn post_key_up(&self, _hwnd: u64, _key_code: u32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn post_mouse_move(&self, _hwnd: u64, _x: i32, _y: i32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn post_mouse_down(&self, _hwnd: u64, _b: u8, _x: i32, _y: i32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn post_mouse_up(&self, _hwnd: u64, _b: u8, _x: i32, _y: i32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn is_window_foreground(&self, _hwnd: u64) -> bool {
        true
    }
}

/// Opaque handle to a Maelstrom runtime + CLI session.
pub struct MaelstromHandle {
    runner: PlatformRuntimeRunner,
    session: CliSessionExecutor,
    multi_radix: Box<maelstrom_core::multi_radix_frame::MultiRadixStateFrame>,
}

/// Zero-JSON `#[repr(C)]` POD summary of `MultiRadixStateFrame` exported across C-ABI FFI.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaelstromMultiRadixSummary {
    pub tick_seq: u64,
    pub rw_dirty_mask: u64,
    pub ro_dirty_cells: u32,
    pub haar_peak_tile: u8,
    pub haar_active_tiles: u8,
    pub reserved: u16,
    pub ro_hypervisor_packed: u64,
    pub rw_slots0_to_3_packed: u64,
}

/// Creates a new offline/mocked `MaelstromHandle` for host integration.
#[no_mangle]
pub extern "C" fn maelstrom_create_offline() -> *mut MaelstromHandle {
    let wt = Arc::new(MockWindowTracker::new());
    let cap = Arc::new(MockScreenCapturer::new());
    let act = Arc::new(FailSafeInputActuator::new_with_backend(
        Arc::new(FfiNoopBackend),
        SafeActuatorConfig::default(),
    ));
    let runner = PlatformRuntimeRunner::new(
        PlatformRunnerConfig::default(),
        wt,
        cap,
        act,
        AutonomousEngineConfig::default(),
        CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
        NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
        OperatingMode::Normal,
        1,
    );
    Box::into_raw(Box::new(MaelstromHandle {
        runner,
        session: CliSessionExecutor::new(),
        multi_radix: Box::new(maelstrom_core::multi_radix_frame::MultiRadixStateFrame::new()),
    }))
}

/// Creates a live Windows `MaelstromHandle` tracking `target_title` with WGC-first
/// (`WgcOrGdiScreenCapturer`, GDI fallback) screen capture, `WindowsRawBackend` input actuation,
/// always-active `FocusSupervisor`, `RecoveryMonitor`, and read-only `WindowsClientProcessProbe`
/// memory validation. On non-Windows hosts this falls back cleanly to the offline handle.
///
/// # Safety
/// `target_title` may be null (defaults to `"WizardGraphicalClient"`) or a valid UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_create_live(
    target_title: *const c_char,
    safe_mode: i32,
) -> *mut MaelstromHandle {
    let title = if target_title.is_null() {
        "WizardGraphicalClient".to_string()
    } else {
        CStr::from_ptr(target_title)
            .to_str()
            .unwrap_or("WizardGraphicalClient")
            .to_string()
    };
    let mode = if safe_mode != 0 {
        OperatingMode::Safe
    } else {
        OperatingMode::Normal
    };

    #[cfg(windows)]
    {
        let wt = Arc::new(WinWindowTracker);
        let cap = Arc::new(WgcOrGdiScreenCapturer::new());
        let act = Arc::new(FailSafeInputActuator::new_native(
            SafeActuatorConfig::default(),
        ));
        let cfg = PlatformRunnerConfig {
            target_title: title,
            auto_attach: true,
            fallback_dimensions: (1280, 720),
        };
        let mut runner = PlatformRuntimeRunner::new(
            cfg,
            wt,
            cap,
            act,
            AutonomousEngineConfig::default(),
            CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
            NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
            mode,
            1,
        );

        if let Ok(hwnd) = runner.attach() {
            let fsup = FocusSupervisor::new(hwnd, FocusSupervisorConfig::default(), 0.0);
            runner = runner.with_focus_supervisor(fsup, Arc::new(WindowsFocusController));
        }

        Box::into_raw(Box::new(MaelstromHandle {
            runner,
            session: CliSessionExecutor::new(),
            multi_radix: Box::new(maelstrom_core::multi_radix_frame::MultiRadixStateFrame::new()),
        }))
    }
    #[cfg(not(windows))]
    {
        let _ = (title, mode);
        maelstrom_create_offline()
    }
}

/// Resolves a desired movement heading using Maelstrom's weighted `DirectionField`
/// (intent-clamped, deadband/smoothing applied, explainable rationale).
///
/// # Safety
/// `handle` and `influences_json` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_resolve_direction(
    handle: *mut MaelstromHandle,
    goal_heading: f64,
    influences_json: *const c_char,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &*handle;
    let influences: Vec<DirectionInfluence> = if influences_json.is_null() {
        Vec::new()
    } else {
        let Ok(raw) = CStr::from_ptr(influences_json).to_str() else {
            return std::ptr::null_mut();
        };
        serde_json::from_str(raw).unwrap_or_default()
    };
    let opts = h.runner.profile_registry().active_profile().field_options;
    let prev = h.runner.last_direction().map(|d| d.heading_rad);
    let json = match DirectionField::resolve(goal_heading, &influences, &opts, prev) {
        Ok(res) => serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string()),
        Err(err) => format!(r#"{{"error":"{}"}}"#, err),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Scores the latest completed movement/mission episode (enforcing receipt requirement).
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_score_latest_episode(
    handle: *mut MaelstromHandle,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &*handle;
    let json = match h.runner.score_latest_episode() {
        Ok(score) => serde_json::to_string(&score).unwrap_or_else(|_| "{}".to_string()),
        Err(err) => format!(r#"{{"error":"{}"}}"#, err),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Samples a Catmull-Rom spline over `[ [x,y], ... ]` waypoints and computes the S-curve
/// speed profile constrained by `KinematicLimits` (`v_max`, `omega_max`, `accel`, `decel`).
///
/// # Safety
/// `waypoints_json` must be a valid UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_smooth_speed_profile(
    waypoints_json: *const c_char,
    samples_per_segment: i32,
    max_velocity: f64,
    max_angular_velocity: f64,
    linear_accel: f64,
    linear_decel: f64,
) -> *mut c_char {
    if waypoints_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(waypoints_json).to_str() else {
        return std::ptr::null_mut();
    };
    let coords: Vec<[f64; 2]> = serde_json::from_str(raw).unwrap_or_default();
    let pts: Vec<maelstrom_core::costmap::Vec2D> = coords
        .into_iter()
        .map(|[x, y]| maelstrom_core::costmap::Vec2D::new(x, y))
        .collect();
    let limits = maelstrom_core::costmap_kinematics::KinematicLimits::new(
        max_velocity,
        max_angular_velocity,
        linear_accel,
        linear_decel,
    );
    let n_samples = samples_per_segment.clamp(1, 64) as usize;
    let json = match maelstrom_core::spline_path::plan_speed_profile(&pts, n_samples, &limits) {
        Ok(profile) => serde_json::to_string(&profile).unwrap_or_else(|_| "[]".to_string()),
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Runs Rust `MovementProfileRegistry::qualify_ab` over saved baseline vs candidate JSON
/// `EpisodeRecord` arrays (enforcing receipts, goal non-regression, and safety floors).
///
/// # Safety
/// `handle`, `baseline_episodes_json`, and `candidate_episodes_json` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_qualify_episodes_ab(
    handle: *mut MaelstromHandle,
    baseline_version: u32,
    candidate_version: u32,
    candidate_profile_json: *const c_char,
    baseline_episodes_json: *const c_char,
    candidate_episodes_json: *const c_char,
) -> *mut c_char {
    if handle.is_null() || baseline_episodes_json.is_null() || candidate_episodes_json.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    if !candidate_profile_json.is_null() {
        if let Ok(raw_prof) = CStr::from_ptr(candidate_profile_json).to_str() {
            if !raw_prof.trim().is_empty() {
                match serde_json::from_str::<MovementProfile>(raw_prof) {
                    Ok(prof) => h.runner.profile_registry_mut().register_candidate(prof),
                    Err(err) => {
                        let msg =
                            format!(r#"{{"error":"Invalid candidate profile JSON: {}"}}"#, err);
                        return CString::new(msg)
                            .map(|c| c.into_raw())
                            .unwrap_or(std::ptr::null_mut());
                    }
                }
            }
        }
    }

    let Ok(base_raw) = CStr::from_ptr(baseline_episodes_json).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(cand_raw) = CStr::from_ptr(candidate_episodes_json).to_str() else {
        return std::ptr::null_mut();
    };

    let baseline_eps: Vec<EpisodeRecord> = match serde_json::from_str(base_raw) {
        Ok(v) => v,
        Err(err) => {
            let msg = format!(r#"{{"error":"Invalid baseline episodes JSON: {}"}}"#, err);
            return CString::new(msg)
                .map(|c| c.into_raw())
                .unwrap_or(std::ptr::null_mut());
        }
    };
    let candidate_eps: Vec<EpisodeRecord> = match serde_json::from_str(cand_raw) {
        Ok(v) => v,
        Err(err) => {
            let msg = format!(r#"{{"error":"Invalid candidate episodes JSON: {}"}}"#, err);
            return CString::new(msg)
                .map(|c| c.into_raw())
                .unwrap_or(std::ptr::null_mut());
        }
    };

    let json = match h.runner.profile_registry().qualify_ab(
        baseline_version,
        candidate_version,
        &baseline_eps,
        &candidate_eps,
    ) {
        Ok(report) => serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_string()),
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Dumps the aircraft black-box `FlightRecorderBuffer` ring frames as JSON for deterministic replay.
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_dump_flight_recorder(
    handle: *mut MaelstromHandle,
    tag: *const c_char,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &*handle;
    let tag_str = if tag.is_null() {
        "ffi-dump"
    } else {
        CStr::from_ptr(tag).to_str().unwrap_or("ffi-dump")
    };
    let frames = h.runner.flight_recorder().dump_snapshot(tag_str);
    let json = serde_json::to_string(&frames).unwrap_or_else(|_| "[]".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Aerospace dual-channel sensor voter comparing memory-hook state vs visual HUD state.
///
/// # Safety
/// Both string pointers may be null (treated as `"Unknown"`) or valid UTF-8 C strings.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_vote_sensor_channels(
    memory_state: *const c_char,
    visual_state: *const c_char,
) -> *mut c_char {
    let mem = if memory_state.is_null() {
        "Unknown"
    } else {
        CStr::from_ptr(memory_state).to_str().unwrap_or("Unknown")
    };
    let vis = if visual_state.is_null() {
        "Unknown"
    } else {
        CStr::from_ptr(visual_state).to_str().unwrap_or("Unknown")
    };
    let vote = DualChannelVoter::vote(mem, vis);
    let json = serde_json::to_string(&vote).unwrap_or_else(|_| "{}".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Ingests a continuous UI-tree / passive hook telemetry snapshot into Maelstrom's
/// `PlatformRuntimeRunner` (`TriggerBus` + `MaelstromDataServer` `broadcast_facts`).
///
/// # Safety
/// `handle` and `snapshot_json` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_ingest_ui_tree(
    handle: *mut MaelstromHandle,
    snapshot_json: *const c_char,
) -> *mut c_char {
    if handle.is_null() || snapshot_json.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let Ok(raw) = CStr::from_ptr(snapshot_json).to_str() else {
        return std::ptr::null_mut();
    };
    let snap: maelstrom_core::maelstrom_vm::UiTreeTelemetrySnapshot =
        match serde_json::from_str(raw) {
            Ok(s) => s,
            Err(err) => {
                let msg = format!(r#"{{"error":"Invalid UI-tree snapshot JSON: {}"}}"#, err);
                return CString::new(msg)
                    .map(|c| c.into_raw())
                    .unwrap_or(std::ptr::null_mut());
            }
        };
    let count = h.runner.ingest_ui_tree_snapshot(snap);
    let json = format!(r#"{{"ingested":true,"triggered_count":{}}}"#, count);
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Polls (and optionally drains when `drain != 0`) recent `TriggerBus` outputs.
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_poll_triggered_outputs(
    handle: *mut MaelstromHandle,
    drain: i32,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let items = if drain != 0 {
        h.runner.drain_triggered_outputs()
    } else {
        h.runner.triggered_outputs()
    };
    let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Updates or snapshots W101 timers (`"snapshot"`, `"home_teleport"`, `"commons_teleport"`,
/// `"sigil"`, `"energy"`, `"vitals"`) through the W101 adapter (`W101TimerAndRegenMonitor`).
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer; `event_kind` may be null for `"snapshot"`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_w101_timer_event(
    handle: *mut MaelstromHandle,
    now_ms: f64,
    event_kind: *const c_char,
    value_a: f64,
    value_b: f64,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let kind = if event_kind.is_null() {
        "snapshot"
    } else {
        CStr::from_ptr(event_kind).to_str().unwrap_or("snapshot")
    };
    let timers = h.runner.w101_timers_mut();
    match kind {
        "home_teleport" => timers.mark_home_teleport_used(now_ms),
        "commons_teleport" => timers.mark_commons_teleport_used(now_ms),
        "sigil" => timers.start_sigil_countdown(now_ms, value_a),
        "energy" => timers.record_energy(now_ms, value_a, value_b),
        "vitals" => timers.record_vitals(now_ms, Some(value_a), Some(value_b), false),
        _ => {}
    }
    let snap = timers.snapshot(now_ms);
    let json = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Zero-allocation C-ABI snapshot of hot runtime state (no JSON/UTF-8 allocation on tick).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MaelstromHotTelemetry {
    pub sequence: u64,
    pub timestamp_ms: f64,
    pub health_ratio: f64,
    pub mana_ratio: f64,
    pub energy_regen_per_min: f64,
    pub energy_eta_full_sec: f64,
    pub home_cooldown_sec: f64,
    pub commons_cooldown_sec: f64,
    pub sigil_remaining_sec: f64,
    pub potions: u32,
    pub triggered_count: u32,
    /// Bitmask: bit0=in_combat, bit1=recovery_active, bit2=home_ready, bit3=commons_ready, bit4=sigil_active, bit5=is_clean
    pub flags: u32,
    pub recommended_tick_ms: u32,
    pub reflex_skips: u64,
}

/// Reads hot telemetry directly into caller-provided `MaelstromHotTelemetry` with zero heap allocations.
/// Returns `1` on success, `0` if pointers are null.
///
/// # Safety
/// `handle` and `out` must be valid aligned pointers.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_read_hot_telemetry(
    handle: *mut MaelstromHandle,
    out: *mut MaelstromHotTelemetry,
) -> i32 {
    if handle.is_null() || out.is_null() {
        return 0;
    }
    let h = &*handle;
    let bc = h.runner.last_broadcast();
    let timers = h.runner.w101_timer_snapshot(bc.timestamp_ms);
    let mut flags: u32 = 0;
    if bc.in_combat {
        flags |= 1 << 0;
    }
    if bc.recovery_active {
        flags |= 1 << 1;
    }
    if timers.home_teleport_ready {
        flags |= 1 << 2;
    }
    if timers.commons_teleport_ready {
        flags |= 1 << 3;
    }
    if timers.sigil_active {
        flags |= 1 << 4;
    }
    if h.runner.actuator().is_clean() {
        flags |= 1 << 5;
    }
    *out = MaelstromHotTelemetry {
        sequence: bc.sequence,
        timestamp_ms: bc.timestamp_ms,
        health_ratio: bc.health_ratio.unwrap_or(-1.0),
        mana_ratio: bc.mana_ratio.unwrap_or(-1.0),
        energy_regen_per_min: timers.energy_regen_per_min,
        energy_eta_full_sec: timers.energy_eta_full_sec,
        home_cooldown_sec: timers.home_cooldown_remaining_sec,
        commons_cooldown_sec: timers.commons_cooldown_remaining_sec,
        sigil_remaining_sec: timers.sigil_remaining_sec,
        potions: bc.potions,
        triggered_count: h.runner.triggered_outputs().len() as u32,
        flags,
        recommended_tick_ms: h.runner.recommended_tick_ms() as u32,
        reflex_skips: h.runner.reflex_skips(),
    };
    1
}

#[repr(C)]
pub struct MaelstromTemplateMatch {
    pub found: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    pub confidence: f64,
}

/// Zero-GC multi-scale ZNCC template search over raw BGRA frame &amp; template buffers.
/// Returns `1` on match (populating `out`), `0` if not found or invalid input.
///
/// # Safety
/// `frame_bgra` must point to at least `frame_w * frame_h * 4` bytes,
/// `tpl_bgra` must point to at least `tpl_w * tpl_h * 4` bytes, and `out` must be valid.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_find_template_bgra(
    frame_bgra: *const u8,
    frame_w: u32,
    frame_h: u32,
    tpl_bgra: *const u8,
    tpl_w: u32,
    tpl_h: u32,
    min_confidence: f64,
    out: *mut MaelstromTemplateMatch,
) -> i32 {
    if frame_bgra.is_null() || tpl_bgra.is_null() || out.is_null() {
        return 0;
    }
    let fw = frame_w as usize;
    let fh = frame_h as usize;
    let tw = tpl_w as usize;
    let th = tpl_h as usize;
    let Some(f_len) = fw.checked_mul(fh).and_then(|v| v.checked_mul(4)) else {
        return 0;
    };
    let Some(t_len) = tw.checked_mul(th).and_then(|v| v.checked_mul(4)) else {
        return 0;
    };
    let frame_slice = std::slice::from_raw_parts(frame_bgra, f_len);
    let tpl_slice = std::slice::from_raw_parts(tpl_bgra, t_len);
    match maelstrom_reflex::template_finder::find_template_bgra(
        frame_slice,
        fw,
        fh,
        tpl_slice,
        tw,
        th,
        &[],
        min_confidence,
    ) {
        Some(m) => {
            *out = MaelstromTemplateMatch {
                found: 1,
                x: m.x as i32,
                y: m.y as i32,
                width: m.width as i32,
                height: m.height as i32,
                scale: m.scale,
                confidence: m.confidence,
            };
            1
        }
        None => {
            *out = MaelstromTemplateMatch {
                found: 0,
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                scale: 0.0,
                confidence: 0.0,
            };
            0
        }
    }
}

#[repr(C)]
pub struct MaelstromHandSlotObservation {
    pub slot_index: u32,
    pub is_occupied: i32,
    pub is_castable: i32,
    pub is_enchanted: i32,
    pub mean_luma: f32,
    pub mean_chroma: f32,
}

/// Inspects up to 7 normalized combat hand slot rectangles `[x, y, w, h]` over a raw BGRA8 frame.
/// Returns the number of slots written to `out_slots`.
///
/// # Safety
/// `frame_bgra` must point to `frame_w * frame_h * 4` bytes, `slot_rects_xywh` must point to
/// `slot_count * 4` floats, and `out_slots` must hold `slot_count` entries.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_inspect_combat_hand_bgra(
    frame_bgra: *const u8,
    frame_w: u32,
    frame_h: u32,
    slot_rects_xywh: *const f32,
    slot_count: u32,
    out_slots: *mut MaelstromHandSlotObservation,
) -> u32 {
    if frame_bgra.is_null()
        || slot_rects_xywh.is_null()
        || out_slots.is_null()
        || slot_count == 0
        || slot_count > 16
    {
        return 0;
    }
    let Some(f_len) = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|v| v.checked_mul(4))
    else {
        return 0;
    };
    let frame_slice = std::slice::from_raw_parts(frame_bgra, f_len);
    let rect_floats = std::slice::from_raw_parts(slot_rects_xywh, (slot_count as usize) * 4);
    let rects: Vec<maelstrom_core::viewport_grid::NormalizedRect> = rect_floats
        .chunks_exact(4)
        .map(|c| maelstrom_core::viewport_grid::NormalizedRect::new(c[0], c[1], c[2], c[3]))
        .collect();
    let results = maelstrom_reflex::combat_hand_vision::inspect_combat_hand_slots(
        frame_slice,
        frame_w,
        frame_h,
        &rects,
    );
    let out_slice = std::slice::from_raw_parts_mut(out_slots, results.len());
    for (dst, src) in out_slice.iter_mut().zip(results.iter()) {
        *dst = MaelstromHandSlotObservation {
            slot_index: src.slot_index as u32,
            is_occupied: i32::from(src.is_occupied),
            is_castable: i32::from(src.is_castable),
            is_enchanted: i32::from(src.is_enchanted),
            mean_luma: src.mean_luma,
            mean_chroma: src.mean_chroma,
        };
    }
    results.len() as u32
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MaelstromInventoryLockObservation {
    pub slot_index: u32,
    pub is_locked: i32,
    pub gold_ratio: f32,
    pub mean_luma: f32,
}

/// Inspects up to 32 normalized inventory padlock-badge rectangles `[x, y, w, h]` over a raw BGRA8 frame.
/// Returns the number of slots written to `out_slots`.
///
/// # Safety
/// `frame_bgra` must point to `frame_w * frame_h * 4` bytes, `slot_rects_xywh` must point to
/// `slot_count * 4` floats, and `out_slots` must hold `slot_count` entries.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_inspect_inventory_locks_bgra(
    frame_bgra: *const u8,
    frame_w: u32,
    frame_h: u32,
    slot_rects_xywh: *const f32,
    slot_count: u32,
    out_slots: *mut MaelstromInventoryLockObservation,
) -> u32 {
    if frame_bgra.is_null()
        || slot_rects_xywh.is_null()
        || out_slots.is_null()
        || slot_count == 0
        || slot_count > 32
    {
        return 0;
    }
    let Some(f_len) = (frame_w as usize)
        .checked_mul(frame_h as usize)
        .and_then(|v| v.checked_mul(4))
    else {
        return 0;
    };
    let frame_slice = std::slice::from_raw_parts(frame_bgra, f_len);
    let rect_floats = std::slice::from_raw_parts(slot_rects_xywh, (slot_count as usize) * 4);
    let rects: Vec<(f32, f32, f32, f32)> = rect_floats
        .chunks_exact(4)
        .map(|c| (c[0], c[1], c[2], c[3]))
        .collect();
    let results = maelstrom_reflex::inventory_lock_vision::inspect_inventory_lock_badges(
        frame_slice,
        frame_w,
        frame_h,
        &rects,
    );
    let out_slice = std::slice::from_raw_parts_mut(out_slots, results.len());
    for (dst, src) in out_slice.iter_mut().zip(results.iter()) {
        *dst = MaelstromInventoryLockObservation {
            slot_index: src.slot_index as u32,
            is_locked: i32::from(src.is_locked),
            gold_ratio: src.gold_ratio,
            mean_luma: src.mean_luma,
        };
    }
    results.len() as u32
}

fn parse_knowledge_pack_value(
    val: &serde_json::Value,
) -> Result<maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack, String> {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;
    if let Some(raw_str) = val.as_str() {
        serde_json::from_str::<CombatKnowledgePack>(raw_str).map_err(|e| e.to_string())
    } else {
        serde_json::from_value::<CombatKnowledgePack>(val.clone()).map_err(|e| e.to_string())
    }
}

fn eval_combat_turn_from_json(raw: &str, all_options: bool) -> Result<String, String> {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;
    let get = |k: &str| {
        obj.get(k)
            .cloned()
            .ok_or_else(|| format!("missing field '{k}'"))
    };
    let mut evaluator: CombatTurnEvaluator =
        serde_json::from_value(get("evaluator")?).map_err(|e| e.to_string())?;
    let pips: CombatPips = serde_json::from_value(get("pips")?).map_err(|e| e.to_string())?;
    let mut hand: Vec<CombatCardCandidate> =
        serde_json::from_value(get("hand")?).map_err(|e| e.to_string())?;
    let mut player: CombatantState =
        serde_json::from_value(get("player")?).map_err(|e| e.to_string())?;
    let mut enemies: Vec<CombatantState> =
        serde_json::from_value(get("enemies")?).map_err(|e| e.to_string())?;

    let use_default_pack = obj
        .get("use_default_w101_pack")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let merge_onto_default = obj
        .get("merge_onto_default")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let overlay_pack = match obj.get("knowledge_pack") {
        Some(v) if !v.is_null() => {
            if v.as_str().is_some_and(|s| s.trim().is_empty()) {
                None
            } else {
                Some(parse_knowledge_pack_value(v)?)
            }
        }
        _ => None,
    };

    if let Some(overlay) = overlay_pack {
        let mut pack = if merge_onto_default {
            let mut base = CombatKnowledgePack::w101_default();
            base.merge(overlay);
            base
        } else {
            overlay
        };
        if !use_default_pack && !merge_onto_default {
            let _ = &mut pack;
        }
        pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);
    } else if use_default_pack {
        let pack = CombatKnowledgePack::w101_default();
        pack.enrich_turn(&mut evaluator, &mut player, &mut enemies, &mut hand);
    }

    if all_options {
        let options = evaluator.evaluate_all_options(&pips, &hand, &player, &enemies);
        serde_json::to_string(&options).map_err(|e| e.to_string())
    } else {
        let decision = evaluator.evaluate_turn(&pips, &hand, &player, &enemies);
        serde_json::to_string(&decision).map_err(|e| e.to_string())
    }
}

/// Returns the canonical default Wizard101 `CombatKnowledgePack` serialized as pretty JSON
/// so game packs can seed or customize `combat_knowledge.json` (free with `maelstrom_free_string`).
#[no_mangle]
pub extern "C" fn maelstrom_default_combat_knowledge_pack_json() -> *mut c_char {
    let pack = maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack::w101_default();
    let json = serde_json::to_string_pretty(&pack).unwrap_or_else(|_| "{}".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_combat_aux_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::combat_turn_evaluator::SpellCardType;
    use maelstrom_w101::pet_and_cantrip_arbiter::{
        CantripArbiterConfig, CantripEnergyPool, PetAndCantripArbiter, PetCombatState,
    };
    use maelstrom_w101::treasure_card_quiver::{
        DiscardSelector, SideboardQuiver, TcDrawEvaluator, TcDrawPolicyConfig,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let current_round = obj
        .get("current_round")
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as u32;
    let pips: CombatPips = obj
        .get("pips")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let hand: Vec<CombatCardCandidate> = obj
        .get("hand")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let player: CombatantState = obj
        .get("player")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| CombatantState::new(4, "Player", MagicSchool::Fire, 1000.0));
    let enemies: Vec<CombatantState> = obj
        .get("enemies")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let gear_damage_multiplier = obj
        .get("gear_damage_multiplier")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let remaining_deck_count = obj
        .get("remaining_deck_count")
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);
    let planned_card_type: Option<SpellCardType> = obj
        .get("planned_card_type")
        .cloned()
        .filter(|v| !v.is_null())
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?;

    let tc_policy: TcDrawPolicyConfig = obj
        .get("tc_policy")
        .cloned()
        .filter(|v| !v.is_null())
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let use_starter_quiver = obj
        .get("use_starter_quiver")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let quiver: SideboardQuiver = match obj.get("quiver") {
        Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
        _ if use_starter_quiver => SideboardQuiver::with_starter_kit(player.school),
        _ => SideboardQuiver::default(),
    };
    let pet_state: PetCombatState = obj
        .get("pet_state")
        .cloned()
        .filter(|v| !v.is_null())
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();

    // Normalize wards/prisms to TcDrawEvaluator's conventions (negative ward fraction, negative prism trap sentinel)
    let enemies_for_tc: Vec<CombatantState> = enemies
        .iter()
        .map(|e| {
            let mut copy = e.clone();
            copy.wards = copy.wards.into_iter().map(|w| -w.abs()).collect();
            if !copy.active_prisms.is_empty() && !copy.traps.iter().any(|&t| t < 0.0) {
                copy.traps.push(-0.35);
            }
            copy
        })
        .collect();

    let total_pips = pips.effective_pips(player.school, player.school);
    let tc_demand = TcDrawEvaluator::evaluate_demand(
        &tc_policy,
        &quiver,
        &pips,
        &hand,
        &player,
        &enemies_for_tc,
        1.0 + gear_damage_multiplier.max(0.0),
    );
    let recommended_tc = tc_demand
        .as_ref()
        .and_then(|d| quiver.find_best_for_demand(d.category, total_pips))
        .cloned();
    let discard_slot_for_tc = if tc_demand.is_some() && hand.len() >= tc_policy.max_hand_size {
        DiscardSelector::select_discard_slot(&hand, total_pips, player.health_ratio())
    } else {
        None
    };

    let has_playable_hand_attack = hand.iter().any(|c| {
        matches!(
            c.card_type,
            SpellCardType::DamageSingle | SpellCardType::DamageAoE | SpellCardType::DamageOverTime
        ) && pips.can_afford(c, player.school)
    });
    let has_reshuffle_in_hand = hand
        .iter()
        .any(|c| c.name.to_ascii_lowercase().contains("reshuffle"));
    let has_reshuffle_tc = quiver
        .available_cards()
        .iter()
        .any(|c| c.name.to_ascii_lowercase().contains("reshuffle") && c.pip_cost <= total_pips);
    let reshuffle_needed = remaining_deck_count == Some(0)
        && !has_playable_hand_attack
        && (has_reshuffle_in_hand || has_reshuffle_tc || hand.is_empty());

    let mut arbiter = PetAndCantripArbiter::new(
        pet_state,
        CantripEnergyPool::default(),
        CantripArbiterConfig::default(),
    );
    let pet_will_cast =
        arbiter.evaluate_pet_combat_turn(current_round, &player, &enemies, planned_card_type);

    let out = serde_json::json!({
        "tc_demand": tc_demand,
        "recommended_tc": recommended_tc,
        "discard_slot_for_tc": discard_slot_for_tc,
        "reshuffle_needed": reshuffle_needed,
        "has_reshuffle_tc": has_reshuffle_tc,
        "pet_will_cast": pet_will_cast,
        "updated_pet_state": arbiter.pet_state,
    });
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// Evaluates auxiliary free/pre-turn combat actions in one call:
/// Sideboard Treasure Card demand (`TcDrawEvaluator` + `DiscardSelector`), deck exhaustion
/// *Reshuffle* readiness, and Pet Will-Cast synergy (`PetAndCantripArbiter`).
/// Returns JSON or `{"error":"..."}` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_combat_aux_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_combat_aux_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn parse_world_topology_value(
    val: &serde_json::Value,
) -> Result<maelstrom_w101::world_topology_pack::WorldTopologyPack, String> {
    use maelstrom_w101::world_topology_pack::WorldTopologyPack;
    if let Some(raw_str) = val.as_str() {
        serde_json::from_str::<WorldTopologyPack>(raw_str).map_err(|e| e.to_string())
    } else {
        serde_json::from_value::<WorldTopologyPack>(val.clone()).map_err(|e| e.to_string())
    }
}

/// Exports the canonical default Wizard101 `WorldTopologyPack` as pretty JSON
/// so game packs can seed or customize `world_topology.json` (free with `maelstrom_free_string`).
#[no_mangle]
pub extern "C" fn maelstrom_default_world_topology_pack_json() -> *mut c_char {
    let pack = maelstrom_w101::world_topology_pack::WorldTopologyPack::w101_default();
    let json = serde_json::to_string_pretty(&pack).unwrap_or_else(|_| "{}".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_navigation_leg_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::navigation_conductor::{NavigationConductor, NavigationLegRequest};
    use maelstrom_w101::world_topology_pack::WorldTopologyPack;

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let merge_onto_default = obj
        .get("merge_onto_default")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mut pack = WorldTopologyPack::w101_default();
    if let Some(tp_val) = obj.get("topology_pack").filter(|v| !v.is_null()) {
        if !tp_val.as_str().is_some_and(|s| s.trim().is_empty()) {
            let overlay = parse_world_topology_value(tp_val)?;
            if merge_onto_default {
                pack.merge(overlay);
            } else {
                pack = overlay;
            }
        }
    }

    let req: NavigationLegRequest = if let Some(inner) = obj.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };

    let leg = NavigationConductor::plan_next_leg(&pack, &req);
    serde_json::to_string(&leg).map_err(|e| e.to_string())
}

/// Plans a single epoch-fenced navigation leg (`PlannedNavigationLeg`) via `NavigationConductor`
/// and `WorldTopologyPack` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_navigation_leg_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_navigation_leg_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn distill_topology_anchor_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::navigation_conductor::NavigationConductor;
    use maelstrom_w101::world_topology_pack::WorldTopologyPack;

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let mut overlay = match obj.get("topology_pack").filter(|v| !v.is_null()) {
        Some(tp_val) if !tp_val.as_str().is_some_and(|s| s.trim().is_empty()) => {
            parse_world_topology_value(tp_val)?
        }
        _ => WorldTopologyPack {
            pack_id: "w101.topology.distilled".to_string(),
            version: 1,
            zones: Vec::new(),
            links: Vec::new(),
            anchors: Vec::new(),
        },
    };

    let zone = obj
        .get("zone")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing field 'zone'".to_string())?;
    let target_name = obj
        .get("target_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing field 'target_name'".to_string())?;
    let x = obj.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let y = obj.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let z = obj.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let observed_prompt = obj.get("observed_prompt").and_then(|v| v.as_str());
    let is_sigil = obj
        .get("is_sigil")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let anchor = NavigationConductor::distill_arrived_anchor(
        zone,
        target_name,
        x,
        y,
        z,
        observed_prompt,
        is_sigil,
    );
    overlay.upsert_distilled_anchor(anchor);
    serde_json::to_string_pretty(&overlay).map_err(|e| e.to_string())
}

/// Distills a newly discovered Tier-2 Quest Arrow arrival anchor into a `WorldTopologyPack`
/// overlay JSON so the game workspace remembers the coordinates on future visits
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_distill_topology_anchor_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match distill_topology_anchor_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_dungeon_instance_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::dungeon_instance_conductor::{
        DungeonInstanceConductor, DungeonInstanceContext,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let ctx: DungeonInstanceContext = if let Some(inner) = val.get("context") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };

    let decision = DungeonInstanceConductor::evaluate(&ctx);
    serde_json::to_string(&decision).map_err(|e| e.to_string())
}

/// Evaluates an active sigil/dungeon interior step via `DungeonInstanceConductor`
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_dungeon_instance_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_dungeon_instance_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn distill_combat_encounter_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::combat_knowledge_pack::{
        CombatKnowledgePack, DistilledEncounterObservation,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let mut overlay = match obj.get("knowledge_pack").filter(|v| !v.is_null()) {
        Some(kp_val) if !kp_val.as_str().is_some_and(|s| s.trim().is_empty()) => {
            parse_knowledge_pack_value(kp_val)?
        }
        _ => CombatKnowledgePack {
            pack_id: "w101.combat.distilled".to_string(),
            version: 1,
            apply_default_school_affinities: true,
            apply_pve_damage_soft_cap: false,
            school_affinities: Vec::new(),
            spell_rules: Vec::new(),
            boss_profiles: Vec::new(),
        },
    };

    let obs: DistilledEncounterObservation = if let Some(inner) = obj.get("observation") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };

    overlay.distill_encounter_observation(&obs);
    serde_json::to_string_pretty(&overlay).map_err(|e| e.to_string())
}

/// Distills a live-observed boss cheat or school immunity anomaly into a `CombatKnowledgePack`
/// overlay JSON so `combat_knowledge.json` permanently remembers the encounter mechanic
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_distill_combat_encounter_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match distill_combat_encounter_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_side_activity_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::side_activity_conductor::{SideActivityConductor, SideActivityContext};

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let ctx: SideActivityContext = if let Some(inner) = val.get("context") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };

    let decision = SideActivityConductor::evaluate(&ctx);
    serde_json::to_string(&decision).map_err(|e| e.to_string())
}

/// Evaluates safe-hub energy, gardening, crafting/transmutation/Bazaar, and policy-gated
/// Pet Pavilion side activities via `SideActivityConductor` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_side_activity_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_side_activity_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn step_dispatch_supervisor_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_core::dispatch_supervisor::{DispatchSupervisor, OperatingMode, PauseTrigger};

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    // NORMAL is the product default, but a mode that is stated and unrecognised is not NORMAL.
    let default_mode = match obj.get("mode").filter(|v| !v.is_null()) {
        None => OperatingMode::Normal,
        Some(v) => match v.as_str() {
            Some(s) if s.eq_ignore_ascii_case("Normal") => OperatingMode::Normal,
            Some(s) if s.eq_ignore_ascii_case("Safe") => OperatingMode::Safe,
            _ => return Err("mode must be Normal or Safe".to_string()),
        },
    };

    let mut supervisor: DispatchSupervisor = match obj.get("supervisor").filter(|v| !v.is_null()) {
        Some(sv) => serde_json::from_value(sv.clone()).map_err(|e| e.to_string())?,
        None => DispatchSupervisor::new(default_mode),
    };

    let now_ms = obj
        .get("now_ms")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "now_ms is required".to_string())?;
    // A safety fact the caller did not state counts against dispatch.
    let is_verified = obj
        .get("is_verified")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let recovery_required = obj
        .get("recovery_required")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let event = match obj.get("event").filter(|v| !v.is_null()) {
        None => "observe",
        Some(v) => v.as_str().ok_or_else(|| "event must be text".to_string())?,
    };

    match event {
        "start" => supervisor.start(now_ms),
        "loading" => supervisor.implicit_pause(PauseTrigger::Loading, now_ms),
        "focus_lost" => supervisor.implicit_pause(PauseTrigger::FocusLost, now_ms),
        "mouse_activity" => supervisor.implicit_pause(PauseTrigger::MouseActivity, now_ms),
        "verification_lost" => supervisor.implicit_pause(PauseTrigger::VerificationLost, now_ms),
        "explicit_pause" => supervisor.explicit_pause(now_ms),
        "stop" => supervisor.stop(now_ms),
        "resume" => {
            let _ = supervisor.resume(now_ms, is_verified, recovery_required);
        }
        "observe" => supervisor.observe(now_ms, is_verified, recovery_required),
        other => return Err(format!("unknown supervisor event '{other}'")),
    }

    let snap = supervisor.snapshot(now_ms, is_verified, recovery_required);
    serde_json::to_string(&serde_json::json!({
        "supervisor": supervisor,
        "snapshot": snap,
    }))
    .map_err(|e| e.to_string())
}

/// Steps `maelstrom_core::dispatch_supervisor::DispatchSupervisor` (`NORMAL` fluid auto-resume
/// vs. `SAFE` mode, 3000ms sustained quiet, 3000ms visible countdown, explicit latches, and
/// recovery-hold veto) over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_step_dispatch_supervisor_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match step_dispatch_supervisor_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn solve_silver_chest_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::minigame_and_fishing_bridge::{
        evaluate_silver_chest, SilverChestSolveRequest,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: SilverChestSolveRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let plan = evaluate_silver_chest(&req);
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

/// Solves a Silver Chest puzzle (`ShockALock` BFS circuit, `CatchAKey` bomb dodge, `LavaLock`)
/// over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_solve_silver_chest_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match solve_silver_chest_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn solve_potion_motion_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::potion_motion_board::{PotionMotionBoard, PotionMotionMove};
    use std::collections::BTreeSet;

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let grid: Vec<Vec<String>> = match val.get("grid") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
        None => return Err("missing grid field".to_string()),
    };
    let allow_wrapping = val
        .get("allow_wrapping")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let max_displacement = match val.get("max_displacement") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| "invalid max_displacement".to_string())?,
        ),
    };
    let refill = val.get("refill").and_then(|v| v.as_bool()).unwrap_or(false);
    let excluded_vec: Vec<PotionMotionMove> = match val.get("excluded") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
    };

    let board = PotionMotionBoard::new(&grid).map_err(|e| e.to_string())?;
    let excluded: BTreeSet<_> = excluded_vec.into_iter().collect();
    let excluded_ref = if excluded.is_empty() {
        None
    } else {
        Some(&excluded)
    };
    let chosen = if refill {
        board.find_refill_move(excluded_ref)
    } else {
        board
            .find_best_move(allow_wrapping, max_displacement, excluded_ref)
            .map_err(|e| e.to_string())?
    };
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "move": chosen,
    }))
    .map_err(|e| e.to_string())
}

/// Evaluates a Potion Motion board move (`FindBestMove` or refill-aware `FindRefillMove`) over
/// JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_solve_potion_motion_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: Caller guarantees `request_json` is a valid NUL-terminated C string.
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match solve_potion_motion_from_json(raw) {
        Ok(out) => out,
        Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_fishing_step_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::minigame_and_fishing_bridge::{evaluate_fishing_step, FishingStepRequest};

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: FishingStepRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let dec = evaluate_fishing_step(&req);
    serde_json::to_string(&dec).map_err(|e| e.to_string())
}

/// Evaluates an acoustic/kinematic fishing step over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_fishing_step_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_fishing_step_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_pet_game_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::minigame_and_fishing_bridge::{evaluate_pet_game_step, PetGameStepRequest};

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: PetGameStepRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let dec = evaluate_pet_game_step(&req);
    serde_json::to_string(&dec).map_err(|e| e.to_string())
}

/// Evaluates any Pet Pavilion mini-game step (`DanceGame`, `MazeGame`, `GobblerDrop`,
/// `CannonGame`, `GrumpyGobblers`, `ChooChooZoo`) over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_pet_game_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_pet_game_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_fairgrounds_minigame_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::minigame_and_fishing_bridge::{
        evaluate_fairgrounds_minigame, FairgroundsStepRequest,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: FairgroundsStepRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let dec = evaluate_fairgrounds_minigame(&req);
    serde_json::to_string(&dec).map_err(|e| e.to_string())
}

/// Evaluates any Fairgrounds mini-game (`PotionMotion`, `Conjuration`, `SorceryStones`,
/// `ChooChooZoo`, `DuelingDiego`, `DoodleDug`, `SkullRiders`, `HotShots`) over JSON
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_minigame_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_fairgrounds_minigame_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_garden_circle_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::garden_circle_builder::{
        build_garden_circle_plan, GardenCirclePlanRequest,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: GardenCirclePlanRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let plan = build_garden_circle_plan(&req);
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

/// Plans a Single-Layer Advanced-Movement Circle Garden (`69`, `68` center-target, `66`, `60`, `56`)
/// over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_garden_circle_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_garden_circle_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_daily_circuit_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::daily_circuit_orchestrator::{
        DailyCircuitOrchestrator, DailyCircuitRequest,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: DailyCircuitRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let plan = DailyCircuitOrchestrator::plan(&req);
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

/// Plans a multi-wizard daily account circuit (`WiltReviveInfiniteMature`, Blacksmith's Fjord
/// forge harvest, Shared Bank Amber/Mega-Snack consolidation, and pre-logout Energy gear equip)
/// over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_daily_circuit_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_daily_circuit_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_autopilot_tick_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::combat_knowledge_pack::CombatKnowledgePack;
    use maelstrom_w101::quest_combat_autopilot::{AutopilotOrchestrator, AutopilotTickRequest};
    use maelstrom_w101::world_topology_pack::WorldTopologyPack;

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let mut knowledge = CombatKnowledgePack::w101_default();
    if let Some(kp_val) = obj.get("knowledge_pack").filter(|v| !v.is_null()) {
        if !kp_val.as_str().is_some_and(|s| s.trim().is_empty()) {
            let overlay = parse_knowledge_pack_value(kp_val)?;
            knowledge.merge(overlay);
        }
    }

    let mut topology = WorldTopologyPack::w101_default();
    if let Some(tp_val) = obj.get("topology_pack").filter(|v| !v.is_null()) {
        if !tp_val.as_str().is_some_and(|s| s.trim().is_empty()) {
            let overlay = parse_world_topology_value(tp_val)?;
            topology.merge(overlay);
        }
    }

    let req: AutopilotTickRequest = if let Some(inner) = obj.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };

    let decision = AutopilotOrchestrator::evaluate_tick(&req, &knowledge, &topology);
    serde_json::to_string(&decision).map_err(|e| e.to_string())
}

/// Evaluates a unified closed-loop Quest + Auto-Battle + Dungeon + Field Pickup + Side-Activity
/// tick via `AutopilotOrchestrator` over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_autopilot_tick_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_autopilot_tick_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_estate_tapestry_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_core::dispatch_supervisor::DispatchSupervisor;
    use maelstrom_w101::castle_magic_and_estate_orchestrator::{
        CastleMagicAndEstateOrchestrator, CastleMagicConfig, EstateZone, TapestryTeleport,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let goal_zone = obj
        .get("goal_zone")
        .and_then(|v| v.as_str())
        .unwrap_or("BAZAAR");
    let now_ms = obj.get("now_ms").and_then(|v| v.as_f64()).unwrap_or(1000.0);
    let active_prompt = obj.get("active_ui_prompt_text").and_then(|v| v.as_str());

    let mut orch = CastleMagicAndEstateOrchestrator::new(CastleMagicConfig::default());
    orch.set_current_estate_zone(EstateZone::RedBarnFarmExterior);
    orch.start();

    let mut registered: Vec<TapestryTeleport> = Vec::new();
    if let Some(arr) = obj.get("tapestries").and_then(|v| v.as_array()) {
        for item in arr {
            if let Ok(tp) = serde_json::from_value::<TapestryTeleport>(item.clone()) {
                orch.add_tapestry(tp.clone());
                registered.push(tp);
            }
        }
    }
    if registered.is_empty() {
        for tp in [
            TapestryTeleport::new(
                1,
                "Bazaar Tapestry",
                "BAZAAR",
                "WizardCity",
                (4.0, 2.0, 0.0),
            ),
            TapestryTeleport::new(
                2,
                "Pet Pavilion Tapestry",
                "PET_PAVILION",
                "WizardCity",
                (8.0, 2.0, 0.0),
            ),
            TapestryTeleport::new(
                3,
                "Celestia Tapestry",
                "CELESTIA",
                "Celestia",
                (-4.0, 2.0, 0.0),
            ),
            TapestryTeleport::new(
                4,
                "Darkmoor Tapestry",
                "DARKMOOR",
                "Darkmoor",
                (-8.0, 2.0, 0.0),
            ),
        ] {
            orch.add_tapestry(tp.clone());
            registered.push(tp);
        }
    }

    let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
    sup.start(now_ms);

    let matched = registered.iter().find(|tp| {
        tp.destination_zone.eq_ignore_ascii_case(goal_zone)
            || tp
                .destination_zone
                .to_ascii_lowercase()
                .contains(&goal_zone.to_ascii_lowercase())
    });

    if let Some(tp) = matched {
        let _ = orch.start_tapestry_teleport(tp.tapestry_id, now_ms);
    }

    let player_pos = obj.get("player_pos").and_then(|v| {
        let arr = v.as_array()?;
        if arr.len() >= 3 {
            Some((arr[0].as_f64()?, arr[1].as_f64()?, arr[2].as_f64()?))
        } else {
            None
        }
    });
    let receipt = orch.step(now_ms, player_pos, active_prompt, &sup, true);

    if receipt.crown_blocked {
        let out = serde_json::json!({
            "action": "AbortCrownPrompt",
            "key": "ESCAPE",
            "crown_blocked": true,
            "phase": format!("{:?}", receipt.phase),
        });
        return serde_json::to_string(&out).map_err(|e| e.to_string());
    }

    if let Some(tp) = matched {
        let out = serde_json::json!({
            "action": "UseTapestryTeleport",
            "tapestry_id": tp.tapestry_id,
            "tapestry_name": tp.name,
            "destination_zone": tp.destination_zone,
            "world": tp.world,
            "position": tp.position,
            "key": "X",
            "crown_blocked": false,
            "estate_zone": orch.current_estate_zone().as_str(),
            "phase": format!("{:?}", receipt.phase),
        });
        return serde_json::to_string(&out).map_err(|e| e.to_string());
    }

    let out = serde_json::json!({
        "action": "NoMatchingTapestry",
        "goal_zone": goal_zone,
        "crown_blocked": false,
        "tapestry_count": orch.tapestry_count(),
    });
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// Plans Castle Magic estate tapestry fast-travel (Red Barn Farm -> Bazaar/Pet Pavilion/Worlds)
/// via `CastleMagicAndEstateOrchestrator` over JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_estate_tapestry_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_estate_tapestry_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn classify_world_prompt_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::reagent_and_loot_collector::{parse_interact_prompt, WorldInteractKind};

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let prompt_text = val
        .as_object()
        .and_then(|o| o.get("prompt_text"))
        .and_then(|v| v.as_str())
        .or_else(|| val.as_str())
        .unwrap_or("");

    let kind = parse_interact_prompt(prompt_text);
    let crown_blocked = matches!(kind, WorldInteractKind::CrownShopPurchase { .. });
    let out = serde_json::json!({
        "prompt_text": prompt_text,
        "crown_blocked": crown_blocked,
        "kind": kind,
    });
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// Classifies an Overworld HUD interact prompt (`ReagentHarvest`, `WoodenChestLoot`, `SilverChestPuzzle`,
/// `NpcTalk`, `QuestObjectUse`, or forbidden `CrownShopPurchase`) via `parse_interact_prompt`
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_classify_world_prompt_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match classify_world_prompt_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn detect_fishing_splash_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::minigame_and_fishing_bridge::{
        detect_fishing_splash, FishingSplashDetectRequest,
    };

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let req: FishingSplashDetectRequest = if let Some(inner) = val.get("request") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };
    let dec = detect_fishing_splash(&req);
    serde_json::to_string(&dec).map_err(|e| e.to_string())
}

/// Runs the Goertzel + RMS bobber splash detector on PCM float32 audio samples over JSON
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_detect_fishing_splash_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match detect_fishing_splash_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Low-overhead raw PCM float32 bobber splash detection entry point for live WASAPI audio buffers.
/// Returns `1` when a bobber splash cue is detected, `0` when no splash is detected, and `-1` on invalid pointers.
///
/// # Safety
/// `samples_ptr` must be valid for `sample_count` readable `f32` elements; `out_confidence` and
/// `out_snr_ratio` may be null or must point to writable `f64` slots.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_detect_fishing_splash_pcm_f32(
    samples_ptr: *const f32,
    sample_count: usize,
    sample_rate_hz: f64,
    now_ms: f64,
    out_confidence: *mut f64,
    out_snr_ratio: *mut f64,
) -> i32 {
    use maelstrom_w101::minigame_and_fishing_bridge::{
        detect_fishing_splash, FishingSplashDetectRequest,
    };

    if samples_ptr.is_null() || sample_count == 0 {
        return -1;
    }
    let samples = std::slice::from_raw_parts(samples_ptr, sample_count).to_vec();
    let dec = detect_fishing_splash(&FishingSplashDetectRequest {
        sample_rate_hz,
        now_ms,
        samples,
        ..Default::default()
    });
    if !out_confidence.is_null() {
        *out_confidence = dec.confidence;
    }
    if !out_snr_ratio.is_null() {
        *out_snr_ratio = dec.snr_ratio;
    }
    i32::from(dec.splash_detected)
}

fn distill_demonstration_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::demonstration_pack_distiller::{
        distill_demonstration, DemonstrationDistillRequest,
    };
    use maelstrom_w101::world_topology_pack::WorldTopologyPack;

    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;

    let overlay = match obj.get("topology_pack").filter(|v| !v.is_null()) {
        Some(tp_val) if !tp_val.as_str().is_some_and(|s| s.trim().is_empty()) => {
            parse_world_topology_value(tp_val)?
        }
        _ => WorldTopologyPack {
            pack_id: "w101.topology.distilled".to_string(),
            version: 1,
            zones: Vec::new(),
            links: Vec::new(),
            anchors: Vec::new(),
        },
    };

    let req: DemonstrationDistillRequest = if let Some(inner) = obj.get("demonstration") {
        serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?
    } else {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    };

    let outcome = distill_demonstration(overlay, &req);
    serde_json::to_string_pretty(&outcome).map_err(|e| e.to_string())
}

/// Distills a recorded human walkthrough demonstration into Repeatable Tier-1 `WorldTopologyPack`
/// corridors/portals/anchors and synthesized `SpellbookCard`s (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_distill_demonstration_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match distill_demonstration_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Evaluates a combat turn using `maelstrom_w101::combat_turn_evaluator::CombatTurnEvaluator`.
/// Accepts a JSON object with `evaluator`, `pips`, `hand`, `player`, `enemies` and returns
/// JSON `CombatDecision` or `{"error":"..."}` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_combat_turn_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_combat_turn_from_json(raw, false) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Evaluates and ranks every legal combat option (`ScoredCombatOption[]`) for a turn.
/// Accepts the same JSON payload as `maelstrom_evaluate_combat_turn_json` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_combat_options_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_combat_turn_from_json(raw, true) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_deck_from_json(raw: &str) -> Result<String, String> {
    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;
    let profile: WizardProfile = obj
        .get("profile")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let tag: maelstrom_core::goap::DeckProfileTag = obj
        .get("tag")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or(maelstrom_core::goap::DeckProfileTag::MobAoE);
    let unlocked: Vec<SpellInventoryEntry> = obj
        .get("unlocked")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let current_deck: Vec<DeckCardEntry> = obj
        .get("current_deck")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let plan = CombatDeckBuilder::synthesize_from_unlocked(&profile, tag, &unlocked, &current_deck);
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

/// Synthesizes a lean combat `DeckProfile` and removal-first `DeckDiffOp[]` via `CombatDeckBuilder`.
/// Accepts JSON `{ profile?, tag?, unlocked?, current_deck? }` and returns JSON `DeckBuildPlan`
/// or `{"error":"..."}` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_deck_json(request_json: *const c_char) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_deck_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_amber_spellements_from_json(raw: &str) -> Result<String, String> {
    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = val
        .as_object()
        .ok_or_else(|| "request must be a JSON object".to_string())?;
    let profile: WizardProfile = obj
        .get("profile")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let mode: SpellActivityMode = obj
        .get("mode")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let dual_fire_life = obj
        .get("dual_fire_life")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let plan =
        IntentDecomposer::plan_fire_life_amber_and_spellements(&profile, mode, dual_fire_life);
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

/// Plans Fire/Life Amber gathering routes and PathA/PathB spellement priorities for
/// `Questing` or `Farming` via `IntentDecomposer::plan_fire_life_amber_and_spellements`.
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_amber_spellements_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_amber_spellements_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn eval_progression_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::progression_supervisor::{ProgressionContext, ProgressionSupervisor};
    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let (sup, ctx): (ProgressionSupervisor, ProgressionContext) = if let Some(obj) = val.as_object()
    {
        if obj.contains_key("context") {
            let s: ProgressionSupervisor = obj
                .get("supervisor")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            let c: ProgressionContext = obj
                .get("context")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            (s, c)
        } else {
            (
                ProgressionSupervisor::default(),
                serde_json::from_value(val).map_err(|e| e.to_string())?,
            )
        }
    } else {
        return Err("request must be a JSON object".to_string());
    };
    let decision = sup.evaluate(&ctx);
    serde_json::to_string(&decision).map_err(|e| e.to_string())
}

/// Evaluates Tutorial-to-Endgame progression via `ProgressionSupervisor`.
/// Accepts JSON `ProgressionContext` (or `{ supervisor?, context }`) and returns JSON `ProgressionDecision`
/// or `{"error":"..."}` (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_evaluate_progression_json(
    request_json: *const c_char,
) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match eval_progression_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn plan_inventory_from_json(raw: &str) -> Result<String, String> {
    use maelstrom_w101::inventory_manager::{InventoryManager, InventorySnapshot};
    let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let (mgr, snap): (InventoryManager, InventorySnapshot) = if let Some(obj) = val.as_object() {
        if obj.contains_key("snapshot") {
            let m: InventoryManager = obj
                .get("manager")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            let s: InventorySnapshot = obj
                .get("snapshot")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            (m, s)
        } else {
            (
                InventoryManager::default(),
                serde_json::from_value(val).map_err(|e| e.to_string())?,
            )
        }
    } else {
        return Err("request must be a JSON object".to_string());
    };
    let plan = mgr.plan_cleanup(&snap);
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

/// Plans gear upgrades, protected banking, Bazaar/quick-sell liquidation, and gold-cap sinks
/// via `InventoryManager::plan_cleanup`. Returns JSON `InventoryCleanupPlan` or `{"error":"..."}`
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `request_json` must be a valid NUL-terminated UTF-8 string pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_plan_inventory_json(request_json: *const c_char) -> *mut c_char {
    if request_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = CStr::from_ptr(request_json).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match plan_inventory_from_json(raw) {
        Ok(out) => out,
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Executes a single CLI command line against the handle. Caller must free returned string with `maelstrom_free_string`.
///
/// # Safety
/// `handle` must be a valid pointer from `maelstrom_create_offline`, and `cmd` must be a valid null-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_execute_cli(
    handle: *mut MaelstromHandle,
    cmd: *const c_char,
    now_ms: f64,
) -> *mut c_char {
    if handle.is_null() || cmd.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let Ok(line) = CStr::from_ptr(cmd).to_str() else {
        return std::ptr::null_mut();
    };
    let out = match h.session.execute_line(&mut h.runner, line, now_ms) {
        Ok(rep) => rep.output_text,
        Err(e) => format!("Error: {}", e),
    };
    CString::new(out)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Advances the runtime by one tick and returns `1` if actuator latches are clean, `0` otherwise.
///
/// # Safety
/// `handle` must be a valid pointer from `maelstrom_create_offline`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_tick_and_is_clean(
    handle: *mut MaelstromHandle,
    now_ms: f64,
) -> i32 {
    if handle.is_null() {
        return 0;
    }
    let h = &mut *handle;
    let rep = h
        .runner
        .tick(now_ms, None, &[], None, None, None, None, false, true);
    if rep.is_clean {
        1
    } else {
        0
    }
}

/// Validates client memory descriptors on a fresh run, detecting shifts and defragmenting
/// memory availability. Returns a JSON `MemoryValidationReport` (free with `maelstrom_free_string`).
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer and `sample_json` a valid UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_validate_memory(
    handle: *mut MaelstromHandle,
    now_ms: f64,
    sample_json: *const c_char,
) -> *mut c_char {
    if handle.is_null() || sample_json.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let Ok(raw) = CStr::from_ptr(sample_json).to_str() else {
        return std::ptr::null_mut();
    };
    let sample = match serde_json::from_str::<maelstrom_core::maelstrom_vm::ClientMemorySample>(raw)
    {
        Ok(s) => s,
        Err(_) => maelstrom_core::maelstrom_vm::ClientMemorySample {
            process_id: 0,
            image_hash: raw.trim().to_string(),
            module_base: 0,
            observed_blocks: Vec::new(),
        },
    };
    let report = h.runner.validate_fresh_run_memory(now_ms, &sample);
    let json = serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_string());
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Returns the latest Maelstrom `BroadcastSnapshot` JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_broadcast_snapshot(handle: *mut MaelstromHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let json = h.runner.data_server().latest_json();
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Plans a "Google Maps" route from the runner's current zone (`Here`) to `destination_x`,
/// returning JSON `RoutePlan` or `{"error":"..."}` (free with `maelstrom_free_string`).
///
/// # Safety
/// `handle` and `destination_x` must be valid pointers.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_route_to(
    handle: *mut MaelstromHandle,
    destination_x: *const c_char,
    now_ms: f64,
) -> *mut c_char {
    if handle.is_null() || destination_x.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let Ok(dest) = CStr::from_ptr(destination_x).to_str() else {
        return std::ptr::null_mut();
    };
    let json = match h.runner.route_to(dest, now_ms) {
        Ok(plan) => serde_json::to_string(&plan).unwrap_or_else(|_| "{}".to_string()),
        Err(err) => format!(r#"{{"error":"{}"}}"#, err.replace('"', "'")),
    };
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Triggers a non-idle safe stop cleanly through `RecoveryMonitor` (never panic-stops),
/// returning recovery phase JSON (free with `maelstrom_free_string`).
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_safe_stop(
    handle: *mut MaelstromHandle,
    reason: *const c_char,
    now_ms: f64,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &mut *handle;
    let why = if reason.is_null() {
        "ffi-safe-stop"
    } else {
        CStr::from_ptr(reason).to_str().unwrap_or("ffi-safe-stop")
    };
    let phase = h.runner.safe_stop(why, now_ms);
    let json = format!(
        r#"{{"phase":"{:?}","clean":{}}}"#,
        phase,
        h.runner.actuator().is_clean()
    );
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Publishes a typed domain JSON update onto `MaelstromDataServer::categorized` for `topic_bit`
/// (`1=Context`, `2=Knowledge`, `4=Intent`, `8=Resources`, `16=Actions`, `32=Governance`).
/// Returns the new monotonic domain revision (`>= 1`), or `-1` on invalid pointer, topic, or JSON.
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer and `domain_json` a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_data_publish_domain_json(
    handle: *mut MaelstromHandle,
    topic_bit: u32,
    domain_json: *const c_char,
) -> i64 {
    if handle.is_null() || domain_json.is_null() {
        return -1;
    }
    let h = &mut *handle;
    let Ok(raw) = CStr::from_ptr(domain_json).to_str() else {
        return -1;
    };
    match h
        .runner
        .data_server_mut()
        .publish_domain_json(topic_bit, raw)
    {
        Ok(rev) => rev as i64,
        Err(_) => -1,
    }
}

/// Returns a topic-filtered `CategorizedDataSnapshot` JSON string from `MaelstromDataServer`
/// (free with `maelstrom_free_string`).
///
/// # Safety
/// `handle` must be a valid `MaelstromHandle` pointer.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_data_snapshot_domains_json(
    handle: *mut MaelstromHandle,
    topic_mask: u32,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = &*handle;
    let json = h.runner.data_server().snapshot_domains_json(topic_mask);
    CString::new(json)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Frees a C string allocated by `maelstrom_execute_cli`.
///
/// # Safety
/// `ptr` must be null or a pointer returned by `maelstrom_execute_cli`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

/// Borrows a `KnowledgeRevisionIndex` from JSON and looks up `entity_name` (`display_name`),
/// returning the serialized `KnowledgeEntityRecord` JSON or `null` if absent.
///
/// # Safety
/// `index_json` and `entity_name` must be valid null-terminated UTF-8 C strings.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_knowledge_lookup_entity_json(
    index_json: *const c_char,
    entity_name: *const c_char,
) -> *mut c_char {
    if index_json.is_null() || entity_name.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(idx_str) = CStr::from_ptr(index_json).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(name_str) = CStr::from_ptr(entity_name).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(index) = serde_json::from_str::<KnowledgeRevisionIndex>(idx_str) else {
        return std::ptr::null_mut();
    };
    let out = match index.borrow_by_name(name_str) {
        Some(entity) => serde_json::to_string(entity).unwrap_or_else(|_| "null".to_string()),
        None => "null".to_string(),
    };
    CString::new(out)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Validates a serialized `DecisionRecord` (`schema_version == 1`, non-empty `decision_id`,
/// `deny_unknown_fields`). Returns `1` when valid, `0` otherwise.
///
/// # Safety
/// `record_json` must be a valid null-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_decision_record_validate_json(
    record_json: *const c_char,
) -> i32 {
    if record_json.is_null() {
        return 0;
    }
    let Ok(raw) = CStr::from_ptr(record_json).to_str() else {
        return 0;
    };
    match serde_json::from_str::<DecisionRecord>(raw) {
        Ok(rec) if rec.schema_version == 1 && !rec.decision_id.trim().is_empty() => 1,
        _ => 0,
    }
}

/// Writes a bounded `RW` utility proposal (`slot_index` in `0..64`) into `handle`'s
/// `MultiRadixStateFrame` without JSON serialization. Returns `1` on success, `0` on invalid args.
///
/// # Safety
/// `handle` must be null or a valid pointer obtained from `maelstrom_create_offline` / `maelstrom_create_live`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_propose_multi_radix_rw_slot(
    handle: *mut MaelstromHandle,
    slot_index: u32,
    word: u16,
) -> i32 {
    if handle.is_null() {
        return 0;
    }
    // SAFETY: Non-null `handle` validated above; caller owns exclusive FFI access on this handle.
    let h = &mut *handle;
    match h
        .multi_radix
        .utility_view()
        .propose_rw_slot(slot_index as usize, word)
    {
        Ok(()) => 1,
        Err(_) => 0,
    }
}

/// Synchronizes `RO` truth row `0` from `handle.runner` and exports a zero-JSON `#[repr(C)]`
/// [`MaelstromMultiRadixSummary`] snapshot (including 2D Haar wavelet detail energy).
/// Returns `1` on success, `0` on null pointer.
///
/// # Safety
/// `handle` and `out_summary` must be null or valid, aligned, writable pointers.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_read_multi_radix_summary(
    handle: *mut MaelstromHandle,
    out_summary: *mut MaelstromMultiRadixSummary,
) -> i32 {
    if handle.is_null() || out_summary.is_null() {
        return 0;
    }
    // SAFETY: Both pointers are checked non-null above and follow C-ABI single-caller contract.
    let h = &mut *handle;
    let next_seq = h.multi_radix.tick_seq().saturating_add(1);
    let is_clean = u16::from(h.runner.actuator().is_clean());
    let bc = h.runner.last_broadcast();
    let in_combat = u16::from(bc.in_combat);
    let recovery = u16::from(bc.recovery_active);
    {
        let mut truth = h.multi_radix.truth_writer();
        truth.begin_tick(next_seq);
        truth.write_ro_cell(0, 0, is_clean);
        truth.write_ro_cell(1, 0, in_combat);
        truth.write_ro_cell(2, 0, recovery);
    }
    let haar = maelstrom_core::multi_radix_frame::compute_haar_wavelet_energy_64x64(
        h.multi_radix.ro_cells(),
        64,
    );
    let ro = h.multi_radix.ro_cells();
    let ro_packed = u64::from(ro[0])
        | (u64::from(ro[1]) << 16)
        | (u64::from(ro[2]) << 32)
        | (u64::from(ro[3]) << 48);
    let rw = h.multi_radix.rw_proposals();
    let rw_packed = u64::from(rw[0])
        | (u64::from(rw[1]) << 16)
        | (u64::from(rw[2]) << 32)
        | (u64::from(rw[3]) << 48);
    // SAFETY: `out_summary` is non-null and aligned for `#[repr(C)] MaelstromMultiRadixSummary`.
    *out_summary = MaelstromMultiRadixSummary {
        tick_seq: h.multi_radix.tick_seq(),
        rw_dirty_mask: h.multi_radix.rw_dirty_mask(),
        ro_dirty_cells: h.multi_radix.popcnt_dirty_ro_cells(),
        haar_peak_tile: haar.peak_tile_index,
        haar_active_tiles: haar.active_tiles_above_floor,
        reserved: 0,
        ro_hypervisor_packed: ro_packed,
        rw_slots0_to_3_packed: rw_packed,
    };
    1
}

/// Destroys a `MaelstromHandle`.
///
/// # Safety
/// `handle` must be null or a valid pointer from `maelstrom_create_offline`.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_destroy(handle: *mut MaelstromHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supervisor_step_assumes_nothing_a_request_leaves_out() {
        let step = |req: serde_json::Value| step_dispatch_supervisor_from_json(&req.to_string());
        let parsed = |req| -> serde_json::Value {
            serde_json::from_str(&step(req).expect("step")).expect("json")
        };
        let paused = parsed(serde_json::json!({"event": "focus_lost", "now_ms": 1000.0}))
            ["supervisor"]
            .clone();

        // Long past the quiet window: without the safety facts the pause must hold.
        let quiet = parsed(serde_json::json!({"supervisor": paused, "now_ms": 60_000.0}));
        assert_eq!(quiet["snapshot"]["may_dispatch"], false);
        let later =
            parsed(serde_json::json!({"supervisor": quiet["supervisor"], "now_ms": 120_000.0}));
        assert_eq!(later["snapshot"]["may_dispatch"], false);

        // With both facts stated, NORMAL mode still resumes after quiet and countdown.
        let facts = |sv: &serde_json::Value, now: f64| {
            parsed(serde_json::json!({"supervisor": sv, "now_ms": now,
                "is_verified": true, "recovery_required": false}))
        };
        let pending = facts(&paused, 60_000.0);
        let running = facts(&pending["supervisor"], 120_000.0);
        assert_eq!(running["snapshot"]["may_dispatch"], true, "{running}");

        // A misspelt pause or mode, or no clock, is an error and not a guess.
        assert!(step(serde_json::json!({"event": "explict_pause", "now_ms": 1.0})).is_err());
        assert!(step(serde_json::json!({"mode": "Saef", "now_ms": 1.0})).is_err());
        assert!(step(serde_json::json!({"event": "start"})).is_err());
    }

    #[test]
    fn test_ffi_lifecycle_and_cli_execution() {
        unsafe {
            let h = maelstrom_create_offline();
            assert!(!h.is_null());

            let cmd = CString::new("status").unwrap();
            let res_ptr = maelstrom_execute_cli(h, cmd.as_ptr(), 100.0);
            assert!(!res_ptr.is_null());
            let res_str = CStr::from_ptr(res_ptr).to_str().unwrap();
            assert!(res_str.contains("Clean=true"));

            maelstrom_free_string(res_ptr);

            let mem_sample = CString::new("build-12fe6958").unwrap();
            let mem_ptr = maelstrom_validate_memory(h, 150.0, mem_sample.as_ptr());
            assert!(!mem_ptr.is_null());
            let mem_str = CStr::from_ptr(mem_ptr).to_str().unwrap();
            assert!(mem_str.contains("\"fresh_run_id\":1"));
            maelstrom_free_string(mem_ptr);

            let dest = CString::new("bazaar").unwrap();
            let route_ptr = maelstrom_route_to(h, dest.as_ptr(), 200.0);
            assert!(!route_ptr.is_null());
            let route_str = CStr::from_ptr(route_ptr).to_str().unwrap();
            assert!(route_str.contains("OldeTown.Bazaar"));
            maelstrom_free_string(route_ptr);

            let bc_ptr = maelstrom_broadcast_snapshot(h);
            assert!(!bc_ptr.is_null());
            let bc_str = CStr::from_ptr(bc_ptr).to_str().unwrap();
            assert!(bc_str.contains("build-12fe6958"));
            maelstrom_free_string(bc_ptr);

            let dir_ptr = maelstrom_resolve_direction(h, 0.0, std::ptr::null());
            assert!(!dir_ptr.is_null());
            let dir_str = CStr::from_ptr(dir_ptr).to_str().unwrap();
            assert!(dir_str.contains("\"clamped\":false"));
            maelstrom_free_string(dir_ptr);

            let score_ptr = maelstrom_score_latest_episode(h);
            assert!(!score_ptr.is_null());
            maelstrom_free_string(score_ptr);

            let prof_json = CString::new(
                serde_json::to_string(&MovementProfile {
                    version: 2,
                    name: "w101-ffi-v2".to_string(),
                    ..MovementProfile::default()
                })
                .unwrap(),
            )
            .unwrap();
            let base_eps = CString::new(r#"[{"episode_id":"b1","profile_version":1,"zone":"Commons","destination":"OldeTown","planned_distance":100.0,"traveled_distance":125.0,"started_ms":0.0,"ended_ms":100.0,"near_misses":0,"recovery_stops":1,"goal_completed":true,"cleanup_receipt_confirmed":true,"steps":[]}]"#).unwrap();
            let cand_eps = CString::new(r#"[{"episode_id":"c1","profile_version":2,"zone":"Commons","destination":"OldeTown","planned_distance":100.0,"traveled_distance":102.0,"started_ms":0.0,"ended_ms":80.0,"near_misses":0,"recovery_stops":0,"goal_completed":true,"cleanup_receipt_confirmed":true,"steps":[]}]"#).unwrap();
            let ab_ptr = maelstrom_qualify_episodes_ab(
                h,
                1,
                2,
                prof_json.as_ptr(),
                base_eps.as_ptr(),
                cand_eps.as_ptr(),
            );
            assert!(!ab_ptr.is_null());
            let ab_str = CStr::from_ptr(ab_ptr).to_str().unwrap();
            assert!(ab_str.contains("\"qualified\":true"));
            maelstrom_free_string(ab_ptr);

            assert_eq!(maelstrom_tick_and_is_clean(h, 220.0), 1);
            let wal_ptr = maelstrom_dump_flight_recorder(h, std::ptr::null());
            assert!(!wal_ptr.is_null());
            let wal_str = CStr::from_ptr(wal_ptr).to_str().unwrap();
            assert!(wal_str.contains("\"sequence\":1"));
            maelstrom_free_string(wal_ptr);

            let m_c = CString::new("Combat").unwrap();
            let v_c = CString::new("Idle").unwrap();
            let vote_ptr = maelstrom_vote_sensor_channels(m_c.as_ptr(), v_c.as_ptr());
            assert!(!vote_ptr.is_null());
            let vote_str = CStr::from_ptr(vote_ptr).to_str().unwrap();
            assert!(vote_str.contains("\"agreed\":false"));
            maelstrom_free_string(vote_ptr);

            let stop_ptr = maelstrom_safe_stop(h, std::ptr::null(), 250.0);
            assert!(!stop_ptr.is_null());
            let stop_str = CStr::from_ptr(stop_ptr).to_str().unwrap();
            assert!(stop_str.contains("\"clean\":true"));
            maelstrom_free_string(stop_ptr);

            let tpl = vec![20u8; 16 * 8 * 4];
            let mut frame = vec![10u8; 64 * 48 * 4];
            for y in 2..6 {
                for x in 3..13 {
                    let t_idx = (y * 16 + x) * 4;
                    let f_idx = ((10 + y) * 64 + (20 + x)) * 4;
                    frame[f_idx..f_idx + 4].copy_from_slice(&[0, 215, 255, 255]);
                    let _ = t_idx;
                }
            }
            let mut tpl_mut = tpl;
            for y in 2..6 {
                for x in 3..13 {
                    let t_idx = (y * 16 + x) * 4;
                    tpl_mut[t_idx..t_idx + 4].copy_from_slice(&[0, 215, 255, 255]);
                }
            }
            let mut m = MaelstromTemplateMatch {
                found: 0,
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                scale: 0.0,
                confidence: 0.0,
            };
            let ok = maelstrom_find_template_bgra(
                frame.as_ptr(),
                64,
                48,
                tpl_mut.as_ptr(),
                16,
                8,
                0.85,
                &mut m,
            );
            assert_eq!(ok, 1);
            assert_eq!(m.found, 1);
            assert!((18..=22).contains(&m.x));

            let rects = [0.25f32, 0.20, 0.25, 0.25];
            let mut slot_frame = vec![0u8; 64 * 48 * 4];
            for px in slot_frame.chunks_exact_mut(4) {
                px.copy_from_slice(&[40, 180, 240, 255]);
            }
            let mut slot_out = MaelstromHandSlotObservation {
                slot_index: 0,
                is_occupied: 0,
                is_castable: 0,
                is_enchanted: 0,
                mean_luma: 0.0,
                mean_chroma: 0.0,
            };
            let inspected = maelstrom_inspect_combat_hand_bgra(
                slot_frame.as_ptr(),
                64,
                48,
                rects.as_ptr(),
                1,
                &mut slot_out,
            );
            assert_eq!(inspected, 1);
            assert_eq!(slot_out.is_occupied, 1);
            assert_eq!(slot_out.is_castable, 1);

            let eval_req = serde_json::json!({
                "evaluator": CombatTurnEvaluator::new(MagicSchool::Fire, 0.25),
                "pips": CombatPips::new(2, 1, 0),
                "hand": [
                    CombatCardCandidate::new(
                        0,
                        "Fire Cat",
                        MagicSchool::Fire,
                        1,
                        maelstrom_w101::combat_turn_evaluator::SpellCardType::DamageSingle,
                    ).with_damage(120.0)
                ],
                "player": CombatantState::new(4, "Player", MagicSchool::Fire, 500.0),
                "enemies": [CombatantState::new(0, "Mob", MagicSchool::Ice, 100.0)],
            });
            let eval_cstr = CString::new(eval_req.to_string()).unwrap();
            let eval_ptr = maelstrom_evaluate_combat_turn_json(eval_cstr.as_ptr());
            assert!(!eval_ptr.is_null());
            let eval_out = CStr::from_ptr(eval_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(eval_ptr);
            assert!(
                eval_out.contains("PlayCard"),
                "unexpected decision: {eval_out}"
            );
            assert!(
                eval_out.contains("Fire Cat"),
                "unexpected decision: {eval_out}"
            );

            let opts_ptr = maelstrom_evaluate_combat_options_json(eval_cstr.as_ptr());
            assert!(!opts_ptr.is_null());
            let opts_out = CStr::from_ptr(opts_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(opts_ptr);
            assert!(
                opts_out.contains("rationale"),
                "unexpected options: {opts_out}"
            );
            assert!(
                opts_out.contains("Pass"),
                "expected Pass option: {opts_out}"
            );

            let deck_req = CString::new(r#"{"tag":"MobAoE"}"#).unwrap();
            let deck_ptr = maelstrom_plan_deck_json(deck_req.as_ptr());
            assert!(!deck_ptr.is_null());
            let deck_out = CStr::from_ptr(deck_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(deck_ptr);
            assert!(
                deck_out.contains("target_deck"),
                "unexpected deck plan: {deck_out}"
            );

            let prog_req = CString::new(
                r#"{"context":{"tutorial_active":true,"tutorial_prompt_id":"step-1"}}"#,
            )
            .unwrap();
            let prog_ptr = maelstrom_evaluate_progression_json(prog_req.as_ptr());
            assert!(!prog_ptr.is_null());
            let prog_out = CStr::from_ptr(prog_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(prog_ptr);
            assert!(
                prog_out.contains("CompleteTutorialPrompt"),
                "unexpected progression decision: {prog_out}"
            );

            let inv_req = CString::new(
                r#"{"current_gold":49000,"max_gold":50000,"items":[{"item_id":"t1","name":"Junk","category":"Trash"}]}"#,
            )
            .unwrap();
            let inv_ptr = maelstrom_plan_inventory_json(inv_req.as_ptr());
            assert!(!inv_ptr.is_null());
            let inv_out = CStr::from_ptr(inv_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(inv_ptr);
            assert!(
                inv_out.contains("GoldSinkPurchase"),
                "unexpected inventory plan: {inv_out}"
            );

            let mut lock_frame = vec![0u8; 32 * 32 * 4];
            for px in lock_frame.chunks_exact_mut(4) {
                px.copy_from_slice(&[30, 190, 240, 255]);
            }
            let lock_rect = [0.1f32, 0.1, 0.5, 0.5];
            let mut lock_obs = MaelstromInventoryLockObservation::default();
            let lock_n = maelstrom_inspect_inventory_locks_bgra(
                lock_frame.as_ptr(),
                32,
                32,
                lock_rect.as_ptr(),
                1,
                &mut lock_obs,
            );
            assert_eq!(lock_n, 1);
            assert_eq!(lock_obs.is_locked, 1);

            // Softcoded CombatKnowledgePack default export + turn enrichment
            let pack_ptr = maelstrom_default_combat_knowledge_pack_json();
            assert!(!pack_ptr.is_null());
            let pack_out = CStr::from_ptr(pack_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(pack_ptr);
            assert!(
                pack_out.contains("w101.combat.default"),
                "unexpected pack json: {pack_out}"
            );

            let prism_turn_req = serde_json::json!({
                "use_default_w101_pack": true,
                "evaluator": CombatTurnEvaluator::new(MagicSchool::Fire, 0.0),
                "pips": CombatPips::new(4, 0, 0),
                "hand": [
                    CombatCardCandidate::new(
                        0,
                        "Sunbird",
                        MagicSchool::Fire,
                        3,
                        maelstrom_w101::combat_turn_evaluator::SpellCardType::DamageSingle,
                    ).with_damage(345.0),
                    CombatCardCandidate::new(
                        1,
                        "Fire Prism",
                        MagicSchool::Fire,
                        0,
                        maelstrom_w101::combat_turn_evaluator::SpellCardType::TrapEnemy,
                    )
                ],
                "player": CombatantState::new(4, "Player", MagicSchool::Fire, 1000.0),
                "enemies": [CombatantState::new(0, "Flame Boss", MagicSchool::Fire, 600.0)],
            });
            let prism_cstr = CString::new(prism_turn_req.to_string()).unwrap();
            let prism_ptr = maelstrom_evaluate_combat_turn_json(prism_cstr.as_ptr());
            assert!(!prism_ptr.is_null());
            let prism_out = CStr::from_ptr(prism_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(prism_ptr);
            assert!(
                prism_out.contains("Fire Prism"),
                "expected softcoded Fire Prism selection: {prism_out}"
            );

            // Auxiliary combat arbiter: Sideboard TC demand + Reshuffle + Pet Will-Cast
            let aux_req = serde_json::json!({
                "current_round": 2,
                "use_starter_quiver": true,
                "remaining_deck_count": 0,
                "planned_card_type": "DamageSingle",
                "pips": CombatPips::new(3, 0, 0),
                "hand": [],
                "player": CombatantState::new(4, "Player", MagicSchool::Fire, 200.0).with_max_health(1000.0),
                "enemies": [CombatantState::new(0, "Boss", MagicSchool::Ice, 800.0)],
                "pet_state": maelstrom_w101::pet_and_cantrip_arbiter::PetCombatState::starter_blade_pet(MagicSchool::Fire),
            });
            let aux_cstr = CString::new(aux_req.to_string()).unwrap();
            let aux_ptr = maelstrom_evaluate_combat_aux_json(aux_cstr.as_ptr());
            assert!(!aux_ptr.is_null());
            let aux_out = CStr::from_ptr(aux_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(aux_ptr);
            assert!(
                aux_out.contains("EmergencyHealNeeded"),
                "expected EmergencyHealNeeded TC demand: {aux_out}"
            );
            assert!(
                aux_out.contains("\"reshuffle_needed\":true"),
                "expected reshuffle_needed when deck=0 and hand empty: {aux_out}"
            );
            assert!(
                aux_out.contains("CastBuff"),
                "expected Pet Will-Cast CastBuff synergy: {aux_out}"
            );

            // Softcoded WorldTopologyPack export + NavigationConductor leg planning + Tier-2 anchor distillation
            let topo_ptr = maelstrom_default_world_topology_pack_json();
            assert!(!topo_ptr.is_null());
            let topo_out = CStr::from_ptr(topo_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(topo_ptr);
            assert!(
                topo_out.contains("\"UNICORN_WAY\"") && topo_out.contains("\"AQUILA\""),
                "expected default world topology zones: {topo_out}"
            );

            let nav_req = serde_json::json!({
                "request": {
                    "current_zone": "UNICORN_WAY",
                    "current_x": -120.0,
                    "current_y": 340.0,
                    "current_z": 0.0,
                    "transition_epoch": 5,
                    "goal_zone": "BAZAAR",
                    "goal_target": "Elik Silverfist",
                    "is_maintenance_detour": true,
                    "mana_ratio": 0.65,
                    "commons_teleport_ready": true,
                }
            });
            let nav_cstr = CString::new(nav_req.to_string()).unwrap();
            let nav_ptr = maelstrom_plan_navigation_leg_json(nav_cstr.as_ptr());
            assert!(!nav_ptr.is_null());
            let nav_out = CStr::from_ptr(nav_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(nav_ptr);
            assert!(
                nav_out.contains("ExecuteFastTravel")
                    && nav_out.contains("\"place_mark_first\":true"),
                "expected Mark + RecallToCommons fast-travel leg: {nav_out}"
            );

            let distill_req = serde_json::json!({
                "zone": "FIRECAT_ALLEY",
                "target_name": "Private Quinn",
                "x": 215.0,
                "y": -440.0,
                "z": 12.0,
                "observed_prompt": "Talk to Private Quinn",
                "is_sigil": false,
            });
            let distill_cstr = CString::new(distill_req.to_string()).unwrap();
            let distill_ptr = maelstrom_distill_topology_anchor_json(distill_cstr.as_ptr());
            assert!(!distill_ptr.is_null());
            let distill_out = CStr::from_ptr(distill_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(distill_ptr);
            assert!(
                distill_out.contains("Private Quinn") && distill_out.contains("FIRECAT_ALLEY"),
                "expected distilled topology anchor overlay JSON: {distill_out}"
            );

            // DungeonInstanceConductor evaluation + CombatKnowledgePack encounter distillation
            let dungeon_req = serde_json::json!({
                "context": {
                    "dungeon_name": "Mount Olympus",
                    "current_floor_index": 2,
                    "total_expected_floors": 3,
                    "is_boss_room": true,
                    "boss_name": "Zeus Sky Father",
                    "boss_school": "Storm",
                    "wizard_school": "Fire",
                    "active_deck_tag": "MobAoE",
                    "health_ratio": 0.90,
                    "mana_ratio": 0.90,
                    "potions_available": 2
                }
            });
            let dungeon_cstr = CString::new(dungeon_req.to_string()).unwrap();
            let dungeon_ptr = maelstrom_evaluate_dungeon_instance_json(dungeon_cstr.as_ptr());
            assert!(!dungeon_ptr.is_null());
            let dungeon_out = CStr::from_ptr(dungeon_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(dungeon_ptr);
            assert!(
                dungeon_out.contains("SwapDungeonDeck") && dungeon_out.contains("BossFeint"),
                "expected pre-boss SwapDungeonDeck -> BossFeint: {dungeon_out}"
            );

            let enc_distill_req = serde_json::json!({
                "observation": {
                    "boss_name": "Belloq",
                    "active_round": 2,
                    "trigger_spell_type": "BladeSelf",
                    "anomaly": "RemovedPlayerBlades"
                }
            });
            let enc_cstr = CString::new(enc_distill_req.to_string()).unwrap();
            let enc_ptr = maelstrom_distill_combat_encounter_json(enc_cstr.as_ptr());
            assert!(!enc_ptr.is_null());
            let enc_out = CStr::from_ptr(enc_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(enc_ptr);
            assert!(
                enc_out.contains("Belloq") && enc_out.contains("ForbidBlades"),
                "expected distilled Belloq ForbidBlades rule: {enc_out}"
            );

            // SideActivityConductor: Crown Shop hard block + energy-cap Pet Pavilion snack policy gate
            let crown_req = serde_json::json!({
                "context": {
                    "active_ui_prompt_text": "Speed up crafting slot with 50 Crowns?"
                }
            });
            let crown_cstr = CString::new(crown_req.to_string()).unwrap();
            let crown_ptr = maelstrom_evaluate_side_activity_json(crown_cstr.as_ptr());
            assert!(!crown_ptr.is_null());
            let crown_out = CStr::from_ptr(crown_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(crown_ptr);
            assert!(
                crown_out.contains("AbortCrownPrompt") && crown_out.contains("ESCAPE"),
                "expected immediate Crown prompt hard block: {crown_out}"
            );

            // Phase 1A: 6-Domain Categorized Data Service FFI exports
            let knowledge_ptr = maelstrom_data_snapshot_domains_json(h, 2);
            assert!(!knowledge_ptr.is_null());
            let knowledge_out = CStr::from_ptr(knowledge_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(knowledge_ptr);
            assert!(
                knowledge_out.contains("WALLARU_HOPE_SPRINGS"),
                "expected pre-seeded WALLARU_HOPE_SPRINGS in knowledge snapshot: {knowledge_out}"
            );

            let intent_update = CString::new(
                r#"{"active_quest_objective":"Defeat Rattlebones","active_quest_zone":"UNICORN_WAY"}"#,
            )
            .unwrap();
            let intent_rev = maelstrom_data_publish_domain_json(h, 4, intent_update.as_ptr());
            assert!(intent_rev >= 1, "expected positive revision: {intent_rev}");

            let intent_ptr = maelstrom_data_snapshot_domains_json(h, 4);
            assert!(!intent_ptr.is_null());
            let intent_out = CStr::from_ptr(intent_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(intent_ptr);
            assert!(
                intent_out.contains("Defeat Rattlebones") && intent_out.contains("UNICORN_WAY"),
                "expected updated intent domain snapshot: {intent_out}"
            );

            // Multi-wizard daily circuit planner FFI export
            let circuit_req = serde_json::json!({
                "wizards": [
                    {
                        "slot_index": 0,
                        "wizard_name": "FFIWizard",
                        "is_active_slot": true,
                        "current_energy": 140,
                        "max_energy": 140,
                        "has_energy_gear_set": true,
                        "is_energy_gear_equipped": false,
                        "has_gardening_house": true,
                        "garden_strategy": "WiltReviveInfiniteMature",
                        "min_full_garden_energy": 40,
                        "canary_progress_to_elder": 0.85,
                        "canary_confidence": 0.96,
                        "mature_count": 68,
                        "has_pending_needs": true,
                        "has_blacksmiths_fjord": true,
                        "forge_ready": true,
                        "current_amber": 15
                    }
                ]
            });
            let circuit_cstr = CString::new(circuit_req.to_string()).unwrap();
            let circuit_ptr = maelstrom_plan_daily_circuit_json(circuit_cstr.as_ptr());
            assert!(!circuit_ptr.is_null());
            let circuit_out = CStr::from_ptr(circuit_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(circuit_ptr);
            assert!(
                circuit_out.contains("HarvestMatureKeepNeeds")
                    && circuit_out.contains("CollectBlacksmithsFjordForge")
                    && circuit_out.contains("EquipEnergyGearBeforeLogout")
                    && circuit_out.contains("\"total_amber_to_bank\":10"),
                "expected full daily circuit actions: {circuit_out}"
            );

            // Unified closed-loop Quest + Auto-Battle + Field Pickup Autopilot FFI export
            let autopilot_req = serde_json::json!({
                "snapshot": {
                    "wizard_level": 32,
                    "wizard_school": "Fire",
                    "current_zone": "WATERWORKS",
                    "quest_tracker_line": "Defeat Luska Charmbeak in Waterworks",
                    "active_boss_name": "Luska Charmbeak",
                    "active_deck_tag": "MobAoE",
                    "is_safe_from_mobs": true
                }
            });
            let auto_cstr = CString::new(autopilot_req.to_string()).unwrap();
            let auto_ptr = maelstrom_evaluate_autopilot_tick_json(auto_cstr.as_ptr());
            assert!(!auto_ptr.is_null());
            let auto_out = CStr::from_ptr(auto_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(auto_ptr);
            assert!(
                auto_out.contains("SwapDeckProfile") && auto_out.contains("BossFeint"),
                "expected AutopilotOrchestrator BossFeint counter-deck swap: {auto_out}"
            );

            // Castle Magic / Housing Tapestry fast-travel FFI export
            let tap_req = serde_json::json!({ "goal_zone": "BAZAAR" });
            let tap_cstr = CString::new(tap_req.to_string()).unwrap();
            let tap_ptr = maelstrom_plan_estate_tapestry_json(tap_cstr.as_ptr());
            assert!(!tap_ptr.is_null());
            let tap_out = CStr::from_ptr(tap_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(tap_ptr);
            assert!(
                tap_out.contains("UseTapestryTeleport") && tap_out.contains("Bazaar Tapestry"),
                "expected Bazaar Tapestry teleport plan: {tap_out}"
            );

            let prompt_req = CString::new(r#"{"prompt_text":"Press X to Collect Amber"}"#).unwrap();
            let prompt_ptr = maelstrom_classify_world_prompt_json(prompt_req.as_ptr());
            assert!(!prompt_ptr.is_null());
            let prompt_out = CStr::from_ptr(prompt_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(prompt_ptr);
            assert!(
                prompt_out.contains("ReagentHarvest") && prompt_out.contains("Exotic"),
                "expected Exotic Amber classification: {prompt_out}"
            );

            // Phase 2 KnowledgeRevisionIndex + DecisionRecord FFI exports
            let idx = KnowledgeRevisionIndex::build(
                "w101",
                "w101-r1",
                vec![maelstrom_core::knowledge_index::KnowledgeEntityRecord {
                    entity_id: "spell.meteor".to_string(),
                    domain_id: "combat".to_string(),
                    kind: "spell".to_string(),
                    display_name: "Meteor Strike".to_string(),
                    attributes: Default::default(),
                }],
                vec![],
            );
            let idx_cstr = CString::new(serde_json::to_string(&idx).unwrap()).unwrap();
            let name_cstr = CString::new("Meteor Strike").unwrap();
            let lookup_ptr =
                maelstrom_knowledge_lookup_entity_json(idx_cstr.as_ptr(), name_cstr.as_ptr());
            assert!(!lookup_ptr.is_null());
            let lookup_out = CStr::from_ptr(lookup_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(lookup_ptr);
            assert!(
                lookup_out.contains("spell.meteor"),
                "expected spell.meteor: {lookup_out}"
            );

            let bad_rec = CString::new(r#"{"schema_version":1,"decision_id":""}"#).unwrap();
            assert_eq!(maelstrom_decision_record_validate_json(bad_rec.as_ptr()), 0);

            assert_eq!(maelstrom_propose_multi_radix_rw_slot(h, 2, 0x0BEE), 1);
            assert_eq!(maelstrom_propose_multi_radix_rw_slot(h, 99, 1), 0);
            let mut mr_sum = MaelstromMultiRadixSummary::default();
            assert_eq!(maelstrom_read_multi_radix_summary(h, &mut mr_sum), 1);
            assert_eq!(mr_sum.tick_seq, 1);
            assert_eq!(mr_sum.rw_dirty_mask, 1u64 << 2);
            assert_eq!((mr_sum.rw_slots0_to_3_packed >> 32) & 0xFFFF, 0x0BEE);

            // Potion Motion solver FFI parity roundtrip (regular + refill + malformed error)
            let pm_req = serde_json::json!({
                "grid": [
                    ["P", "Y", "P", "Y", "B", "P", "G"],
                    ["K", "P", "K", "O", "R", "I", "K"],
                    ["R", "K", "G", "B", "L", "K", "B"],
                    ["C", "L", "I", "O", "C", "Y", "L"],
                    ["P", "B", "C", "R", "O", "G", "K"],
                    ["G", "K", "O", "I", "K", "L", "O"]
                ],
                "allow_wrapping": true,
                "refill": true
            });
            let pm_cstr = CString::new(pm_req.to_string()).unwrap();
            let pm_ptr = maelstrom_solve_potion_motion_json(pm_cstr.as_ptr());
            assert!(!pm_ptr.is_null());
            let pm_out = CStr::from_ptr(pm_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(pm_ptr);
            let pm_val: serde_json::Value = serde_json::from_str(&pm_out).unwrap();
            assert_eq!(pm_val["ok"], true, "{pm_val}");
            assert_eq!(pm_val["move"]["move_type"], "row");
            assert_eq!(pm_val["move"]["index"], 1);
            assert_eq!(pm_val["move"]["displacement"], 2);

            let pm_bad = CString::new(r#"{"grid":[]}"#).unwrap();
            let pm_bad_ptr = maelstrom_solve_potion_motion_json(pm_bad.as_ptr());
            let pm_bad_out = CStr::from_ptr(pm_bad_ptr).to_str().unwrap().to_owned();
            maelstrom_free_string(pm_bad_ptr);
            let pm_bad_val: serde_json::Value = serde_json::from_str(&pm_bad_out).unwrap();
            assert_eq!(pm_bad_val["ok"], false);

            maelstrom_destroy(h);
        }
    }
}
