//! `wasd_modulator`: Continuous 2D H-Bridge `WASD` Sigma-Delta ($\Sigma\Delta$) Vector-to-Digital
//! Modulator, Gaze-Coupled Kinetic Arbiter, and View-C Directional Slip Pre-Warper
//! (`PROP-WASD-SIGMADELTA-01`).
//!
//! # Architecture & Safety Invariants
//! 1. **Key-Agnostic Upstream Intent:** Cards, Pure-Pursuit splines, and VLA/SSM steering heads
//!    emit continuous body-relative [`PlanarMoveIntent`] vectors (`Q0.15` `[-32767, +32767]^2`) —
//!    never raw `Key::W` or `Key::D`.
//! 2. **1st-Order $\Sigma\Delta$ Modulation with Minimum Dwell & Dither:** Replaces fixed-frequency
//!    PWM with an integer error accumulator (`Q0.15`), octant Primary-Carrier vs. Pulsed-Secondary
//!    decomposition, optional $1/\sqrt{2}$ diagonal normalization compensation, immediate SOCD
//!    opposite-cardinal clearing (`!(w && s)` and `!(a && d)`), minimum down/up physics-tick dwell
//!    floors, and bounded Digital-Twin timing dither.
//! 3. **Backend Portability (`ViGEm` vs. Keyboard + Gaze):** Under virtual gamepad channels
//!    ([`crate::focus_mux::ActuationChannel::VirtualGamepadViGEm`]), `(strafe_x_q15, forward_y_q15)`
//!    maps directly to left-stick `(LX, LY)` with zero quantization loss. Under keyboard+mouse,
//!    [`split_heading_for_topology`] divides world heading error between smooth mouse gaze rotation
//!    and lateral `WASD` $\Sigma\Delta$ feathering according to [`crate::engine_profiler::ControlTopology`].
//! 4. **Zero-Allocation `/// hot_path` & Emergency Release:** [`WasdSigmaDeltaModulator::step`]
//!    allocates zero heap memory, acquires zero locks, and [`WasdSigmaDeltaModulator::reset`]
//!    clears all accumulators and emits release edges for any held key on pause/takeover/`F12`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use crate::data_service::{CallSpec, ModuleRegistry};
use crate::digital_twin::SomaticTwinParams;
use crate::engine_profiler::{ControlTopology, SelfCalibratedKinematics};
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_core::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.actuation.wasd_sigma_delta",
        inputs: &["planar-move-intent", "control-topology", "directional-bias"],
        outputs: &["wasd-chord", "key-edge-transitions", "gaze-strafe-split"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "core.onboard.engine-autoprofiler",
        "core.player.digital_twin",
    ],
};

/// Fixed-point `Q0.15` unity constant (`1.0 == 32767`).
pub const Q15_ONE: i32 = 32_767;

/// Duty threshold (`~97.0%` in `Q0.15`) above which an axis locks solid `KeyDown` without pulsing.
pub const SOLID_CARRIER_THRESHOLD_Q15: i32 = 31_800;

/// Fixed-point `Q2.14` unity multiplier (`1.0 == 16384`) for [`DirectionalBiasTable`].
pub const BIAS_Q14_ONE: u16 = 16_384;

/// Abstract locomotion gear requested alongside a [`PlanarMoveIntent`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaceGear {
    /// Precision slow-walk / ledge-guard modifier (`Shift` / walk-mod or throttled primary duty).
    Creep,
    /// Standard run speed (`1.0` carrier).
    #[default]
    Normal,
    /// Sprint modifier engaged (`Ctrl` / sprint-mod).
    Sprint,
}

/// Key-agnostic continuous 2D planar movement intent emitted by Cards, Pure-Pursuit, and VLA heads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanarMoveIntent {
    /// Body-relative lateral strafe in `Q0.15`: `-32767` (West/Left) .. `+32767` (East/Right).
    pub strafe_x_q15: i16,
    /// Body-relative longitudinal drive in `Q0.15`: `-32767` (South/Back) .. `+32767` (North/Forward).
    pub forward_y_q15: i16,
    /// Requested locomotion gear (`Creep`, `Normal`, `Sprint`).
    pub pace_gear: PaceGear,
}

impl PlanarMoveIntent {
    /// Converts floating-point Cartesian components `(vx, vy) in [-1.0, 1.0]^2` into `Q0.15`.
    #[must_use]
    pub fn from_unit_f32(vx: f32, vy: f32, pace_gear: PaceGear) -> Self {
        let sx = (vx.clamp(-1.0, 1.0) * (Q15_ONE as f32)) as i32;
        let fy = (vy.clamp(-1.0, 1.0) * (Q15_ONE as f32)) as i32;
        Self {
            strafe_x_q15: sx.clamp(-Q15_ONE, Q15_ONE) as i16,
            forward_y_q15: fy.clamp(-Q15_ONE, Q15_ONE) as i16,
            pace_gear,
        }
    }

    /// Constructs a [`PlanarMoveIntent`] from a compass angle `heading_from_north_rad` (`0` = North/`+Y`,
    /// `+\pi/2` = East/`+X`, `-\pi/2` = West/`-X`) and normalized `throttle` in `[0.0, 1.0]`.
    #[must_use]
    pub fn from_compass_heading_rad(
        heading_from_north_rad: f32,
        throttle: f32,
        pace_gear: PaceGear,
    ) -> Self {
        let m = throttle.clamp(0.0, 1.0);
        let vx = heading_from_north_rad.sin() * m;
        let vy = heading_from_north_rad.cos() * m;
        Self::from_unit_f32(vx, vy, pace_gear)
    }

    /// Direct lossless virtual-gamepad left-thumbstick tuple `(lx, ly)` for `ViGEm` actuation.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn to_gamepad_left_stick_i16(self) -> (i16, i16) {
        (self.strafe_x_q15, self.forward_y_q15)
    }
}

/// Instantaneous 6-bit keyboard chord emitted by [`WasdSigmaDeltaModulator::step`].
///
/// Guarantees Simultaneous Opposite Cardinal Direction (SOCD) hygiene: `!(w && s)` and `!(a && d)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WasdChord {
    /// Forward cardinal (`W`, `VK_W = 0x57`).
    pub w: bool,
    /// Strafe-left cardinal (`A`, `VK_A = 0x41`).
    pub a: bool,
    /// Reverse cardinal (`S`, `VK_S = 0x53`).
    pub s: bool,
    /// Strafe-right cardinal (`D`, `VK_D = 0x44`).
    pub d: bool,
    /// Walk / sneak modifier (`VK_LSHIFT = 0xA0`).
    pub walk_mod: bool,
    /// Sprint modifier (`VK_LCONTROL = 0xA2`).
    pub sprint_mod: bool,
}

/// Single discrete virtual-key transition (`is_down == false` emitted before `is_down == true`
/// across opposing cardinals so downstream actuators never observe overlapping opposite keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChordEdge {
    /// Windows virtual-key code (`0x57` W, `0x41` A, `0x53` S, `0x44` D, `0xA0` LShift, `0xA2` LCtrl).
    pub vk: u16,
    /// `true` for `KeyDown`, `false` for `KeyUp`.
    pub is_down: bool,
}

impl WasdChord {
    /// Returns `true` when every cardinal and modifier bit is released.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn is_neutral(self) -> bool {
        !(self.w || self.a || self.s || self.d || self.walk_mod || self.sprint_mod)
    }

    /// Computes up to 6 zero-heap [`KeyChordEdge`] transitions transforming `prev` into `self`,
    /// always ordering `KeyUp` releases ahead of `KeyDown` presses so opposite cardinals never
    /// overlap on the wire.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn diff_edges_from(self, prev: Self) -> ([KeyChordEdge; 6], usize) {
        let mut out = [KeyChordEdge {
            vk: 0,
            is_down: false,
        }; 6];
        let mut n = 0usize;
        let pairs: [(u16, bool, bool); 6] = [
            (0x57, prev.w, self.w),
            (0x41, prev.a, self.a),
            (0x53, prev.s, self.s),
            (0x44, prev.d, self.d),
            (0xA0, prev.walk_mod, self.walk_mod),
            (0xA2, prev.sprint_mod, self.sprint_mod),
        ];

        // Pass 1: KeyUp edges first (clean release before opposite press).
        let mut i = 0usize;
        while i < 6 {
            let (vk, was_down, now_down) = pairs[i];
            if was_down && !now_down {
                out[n] = KeyChordEdge { vk, is_down: false };
                n += 1;
            }
            i += 1;
        }
        // Pass 2: KeyDown edges second.
        let mut j = 0usize;
        while j < 6 {
            let (vk, was_down, now_down) = pairs[j];
            if !was_down && now_down {
                out[n] = KeyChordEdge { vk, is_down: true };
                n += 1;
            }
            j += 1;
        }
        (out, n)
    }
}

/// Tuning parameters governing [`WasdSigmaDeltaModulator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorModulatorConfig {
    /// Radial deadzone in `Q0.15` (`0..=32767`; default `3277` $\approx 10\%$).
    pub deadzone_q15: u16,
    /// Minimum ticks a pulsed key stays held down so game physics/animations register cleanly.
    pub min_dwell_down_ticks: u8,
    /// Minimum ticks a pulsed key stays released between taps.
    pub min_dwell_up_ticks: u8,
    /// Compensates for engines normalizing diagonal `W+D` speed by $1/\sqrt{2} \approx 0.7071$.
    pub diagonal_norm_comp: bool,
}

impl Default for VectorModulatorConfig {
    fn default() -> Self {
        Self {
            deadzone_q15: 3_277,
            min_dwell_down_ticks: 4, // ~66 ms @ 60 Hz
            min_dwell_up_ticks: 3,   // ~50 ms @ 60 Hz
            diagonal_norm_comp: true,
        }
    }
}

impl VectorModulatorConfig {
    /// Derives tick-accurate dwell floors from Stage-3 [`SelfCalibratedKinematics`] and Layer-0
    /// [`SomaticTwinParams`] at `tick_hz` (e.g. `60` Hz).
    #[must_use]
    pub fn from_calibrated_kinematics_and_twin(
        kin: &SelfCalibratedKinematics,
        twin: &SomaticTwinParams,
        tick_hz: u32,
    ) -> Self {
        let hz = tick_hz.clamp(10, 240);
        let floor_ms = kin
            .min_reliable_tap_ms
            .max(u64::from(twin.key_dwell_mean_ms))
            .clamp(32, 200);
        let down_ticks = (((floor_ms * u64::from(hz)) + 999) / 1000).clamp(2, 16) as u8;
        let up_ticks = (down_ticks.saturating_sub(1)).max(2);
        Self {
            deadzone_q15: 3_277,
            min_dwell_down_ticks: down_ticks,
            min_dwell_up_ticks: up_ticks,
            diagonal_norm_comp: true,
        }
    }
}

/// View-C `8-Octant × 3-Speed` Directional Inertia & Slip Pre-Warper (`PROP-WASD-SIGMADELTA-01` §4).
///
/// Stores `Q2.14` duty multipliers (`16384 == 1.0x`, clamped to `[0.5x, 1.75x]`) that pre-warp the
/// secondary pulsed axis to compensate for character acceleration lag or low-friction ice/mount slip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectionalBiasTable {
    /// Flat `8 octants * 3 speed bands = 24` multipliers in `Q2.14` (`16384 == 1.0`).
    pub cells_q14: [u16; 24],
}

impl Default for DirectionalBiasTable {
    fn default() -> Self {
        Self {
            cells_q14: [BIAS_Q14_ONE; 24],
        }
    }
}

impl DirectionalBiasTable {
    /// Maps `(strafe_x_q15, forward_y_q15, mag_q15)` to `(octant 0..8, speed_band 0..3)`.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn classify_cell(
        strafe_x_q15: i16,
        forward_y_q15: i16,
        mag_q15: i32,
    ) -> (usize, usize) {
        let ax = (strafe_x_q15 as i32).abs();
        let ay = (forward_y_q15 as i32).abs();
        let octant = match (forward_y_q15 >= 0, strafe_x_q15 >= 0, ay >= ax) {
            (true, true, true) => 0,    // N..NE
            (true, true, false) => 1,   // NE..E
            (false, true, false) => 2,  // E..SE
            (false, true, true) => 3,   // SE..S
            (false, false, true) => 4,  // S..SW
            (false, false, false) => 5, // SW..W
            (true, false, false) => 6,  // W..NW
            (true, false, true) => 7,   // NW..N
        };
        let speed_band = if mag_q15 < 11_000 {
            0
        } else if mag_q15 < 24_000 {
            1
        } else {
            2
        };
        (octant, speed_band)
    }

    /// Looks up the `Q2.14` secondary-axis duty multiplier for `(octant, speed_band)`.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn multiplier_q14(&self, octant: usize, speed_band: usize) -> u16 {
        let idx = (octant & 7) * 3 + (speed_band % 3);
        self.cells_q14[idx]
    }

    /// Nudges `(octant, speed_band)` online when measured travel heading lags (`understeer_permille > 0`,
    /// e.g. high inertia from rest) or leads (`understeer_permille < 0`, e.g. ice/mount slip) the
    /// commanded secondary-axis angle.
    pub fn nudge_from_understeer(
        &mut self,
        octant: usize,
        speed_band: usize,
        understeer_permille: i16,
    ) {
        let idx = (octant & 7) * 3 + (speed_band % 3);
        let delta = (i32::from(understeer_permille) * i32::from(BIAS_Q14_ONE)) / 4_000;
        let updated = (i32::from(self.cells_q14[idx]) + delta).clamp(8_192, 28_672);
        self.cells_q14[idx] = updated as u16;
    }
}

/// Zero-allocation 2-axis 1st-order $\Sigma\Delta$ (`WASD`) modulator state machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WasdSigmaDeltaModulator {
    acc_x: i32,
    acc_y: i32,
    state_x: i8, // -1 = A, 0 = neutral, +1 = D
    state_y: i8, // -1 = S, 0 = neutral, +1 = W
    hold_ticks_x: u8,
    hold_ticks_y: u8,
    last_chord: WasdChord,
}

impl WasdSigmaDeltaModulator {
    /// Returns the most recent [`WasdChord`] held by the modulator.
    ///
    /// /// hot_path
    #[must_use]
    pub const fn last_chord(&self) -> WasdChord {
        self.last_chord
    }

    /// Computes primary and secondary `Q0.15` duty ratios `(duty_x, duty_y)` for `intent` using
    /// optional $1/\sqrt{2}$ diagonal speed-drop compensation and View-C [`DirectionalBiasTable`].
    ///
    /// /// hot_path
    #[must_use]
    pub fn compute_octant_duties_q15(
        intent: PlanarMoveIntent,
        cfg: &VectorModulatorConfig,
        bias: Option<&DirectionalBiasTable>,
    ) -> (i32, i32, i32) {
        let ax = (intent.strafe_x_q15 as i32).abs();
        let ay = (intent.forward_y_q15 as i32).abs();
        let (max_a, min_a) = if ax > ay { (ax, ay) } else { (ay, ax) };
        let mag = (max_a + ((min_a * 3) >> 3)).min(Q15_ONE);

        let bias_q14 = match bias {
            Some(table) => {
                let (oct, band) = DirectionalBiasTable::classify_cell(
                    intent.strafe_x_q15,
                    intent.forward_y_q15,
                    mag,
                );
                i32::from(table.multiplier_q14(oct, band))
            }
            None => i32::from(BIAS_Q14_ONE),
        };

        if ay >= ax {
            let pri = mag;
            let raw_sec = if ay > 0 { (mag * ax) / ay } else { 0 };
            let comp = Self::comp_diag(raw_sec, cfg.diagonal_norm_comp);
            let warped = ((comp * bias_q14) >> 14).clamp(0, Q15_ONE);
            (warped, pri, mag)
        } else {
            let pri = mag;
            let raw_sec = if ax > 0 { (mag * ay) / ax } else { 0 };
            let comp = Self::comp_diag(raw_sec, cfg.diagonal_norm_comp);
            let warped = ((comp * bias_q14) >> 14).clamp(0, Q15_ONE);
            (pri, warped, mag)
        }
    }

    /// Advances the 2-axis $\Sigma\Delta$ modulator by one tick without heap allocation.
    ///
    /// `dither_q15` injects bounded zero-mean Digital-Twin timing variation (`-2048..=+2048`).
    ///
    /// /// hot_path
    pub fn step_with_bias(
        &mut self,
        intent: PlanarMoveIntent,
        cfg: &VectorModulatorConfig,
        bias: Option<&DirectionalBiasTable>,
        dither_q15: i16,
    ) -> WasdChord {
        let ax = (intent.strafe_x_q15 as i32).abs();
        let ay = (intent.forward_y_q15 as i32).abs();
        let mag_sq = ax * ax + ay * ay;
        let dz = i32::from(cfg.deadzone_q15);
        if mag_sq < dz * dz {
            let _ = self.reset();
            return WasdChord::default();
        }

        let (duty_x, duty_y, _) = Self::compute_octant_duties_q15(intent, cfg, bias);
        let sign_x = if intent.strafe_x_q15 > 0 {
            1
        } else if intent.strafe_x_q15 < 0 {
            -1
        } else {
            0
        };
        let sign_y = if intent.forward_y_q15 > 0 {
            1
        } else if intent.forward_y_q15 < 0 {
            -1
        } else {
            0
        };
        let clamped_dither = i32::from(dither_q15).clamp(-4_096, 4_096);

        let active_x = Self::step_axis(
            &mut self.acc_x,
            &mut self.state_x,
            &mut self.hold_ticks_x,
            duty_x,
            sign_x,
            cfg,
            clamped_dither,
        );
        let active_y = Self::step_axis(
            &mut self.acc_y,
            &mut self.state_y,
            &mut self.hold_ticks_y,
            duty_y,
            sign_y,
            cfg,
            -clamped_dither,
        );

        let chord = WasdChord {
            w: active_y > 0,
            s: active_y < 0,
            d: active_x > 0,
            a: active_x < 0,
            walk_mod: intent.pace_gear == PaceGear::Creep,
            sprint_mod: intent.pace_gear == PaceGear::Sprint,
        };
        self.last_chord = chord;
        chord
    }

    /// Convenience single-tick step without a View-C [`DirectionalBiasTable`].
    ///
    /// /// hot_path
    pub fn step(
        &mut self,
        intent: PlanarMoveIntent,
        cfg: &VectorModulatorConfig,
        dither_q15: i16,
    ) -> WasdChord {
        self.step_with_bias(intent, cfg, None, dither_q15)
    }

    /// Resets all phase accumulators and returns the [`KeyChordEdge`] `KeyUp` events needed to
    /// release every currently held key immediately (called on deadzone entry, pause, or `F12`).
    ///
    /// /// hot_path
    pub fn reset(&mut self) -> ([KeyChordEdge; 6], usize) {
        let prev = self.last_chord;
        *self = Self::default();
        WasdChord::default().diff_edges_from(prev)
    }

    /// Exact $1/\sqrt{2}$ diagonal speed-normalization compensation:
    /// When `W` is held $100\%$ and `D` is held for fraction $d$, average velocity is
    /// $V_x = d/\sqrt{2}$ and $V_y = (1 - d) + d/\sqrt{2}$; solving $V_x / V_y = d_{\text{target}}$
    /// yields $d_{\text{comp}} = \frac{\sqrt{2} d_{\text{target}}}{1 + (\sqrt{2} - 1) d_{\text{target}}}$
    /// (`46341 / 32768` $\approx \sqrt{2}$, `13573 / 32768` $\approx \sqrt{2} - 1$).
    ///
    /// /// hot_path
    #[inline]
    const fn comp_diag(sec_q15: i32, enabled: bool) -> i32 {
        if !enabled || sec_q15 <= 0 || sec_q15 >= Q15_ONE {
            return sec_q15;
        }
        let num = 46_341_i64 * (sec_q15 as i64);
        let denom = 32_768_i64 + ((13_573_i64 * (sec_q15 as i64)) >> 15);
        let out = (num / denom) as i32;
        if out > Q15_ONE {
            Q15_ONE
        } else {
            out
        }
    }

    /// Advances one cardinal axis with immediate SOCD opposite-key clearing and min-dwell credit.
    ///
    /// /// hot_path
    #[inline]
    fn step_axis(
        acc: &mut i32,
        state: &mut i8,
        hold_ticks: &mut u8,
        duty_q15: i32,
        target_sign: i8,
        cfg: &VectorModulatorConfig,
        dither: i32,
    ) -> i8 {
        if target_sign == 0 || duty_q15 <= 0 {
            *state = 0;
            *hold_ticks = 0;
            *acc = 0;
            return 0;
        }

        // Immediate reversal clears opposing cardinal lock (clean SOCD).
        if *state != 0 && *state != target_sign {
            *state = 0;
            *hold_ticks = 0;
            *acc = 0;
        }

        // Solid >= 97% carrier bypasses pulsing completely (e.g., W during NNE).
        if duty_q15 >= SOLID_CARRIER_THRESHOLD_Q15 {
            *state = target_sign;
            *hold_ticks = cfg.min_dwell_down_ticks;
            *acc = 0;
            return *state;
        }

        *acc = acc.saturating_add(duty_q15).clamp(-262_144, 262_144);
        *hold_ticks = hold_ticks.saturating_add(1);

        let threshold = (Q15_ONE + dither).max(1_024);
        if *state == 0 {
            if *acc >= threshold && *hold_ticks >= cfg.min_dwell_up_ticks {
                *state = target_sign;
                *hold_ticks = 0;
                *acc -= Q15_ONE;
            }
        } else if *acc < threshold {
            if *hold_ticks >= cfg.min_dwell_down_ticks {
                *state = 0;
                *hold_ticks = 0;
            } else {
                // Borrow credit from future off-time to honor min key-down dwell floor.
                *acc -= Q15_ONE;
            }
        } else {
            *acc -= Q15_ONE;
        }

        *state
    }
}

/// Dual-coupled Gaze + `WASD` steering command emitted by [`split_heading_for_topology`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GazeStrafeSplit {
    /// Camera yaw delta (radians, `+` right / `-` left) routed to smooth mouse rotation.
    pub gaze_yaw_delta_rad: f32,
    /// Body-relative planar movement vector routed to [`WasdSigmaDeltaModulator`] (or `ViGEm`).
    pub planar_intent: PlanarMoveIntent,
}

/// Splits a desired compass heading error `heading_error_rad` (`0` = dead ahead, `+\pi/2` = right)
/// and normalized `lateral_offset_norm` (`[-1.0, +1.0]` corridor centering) between mouse gaze
/// rotation and `WASD` $\Sigma\Delta$ feathering based on [`ControlTopology`] and `combat_target_lock`.
#[must_use]
pub fn split_heading_for_topology(
    topology: ControlTopology,
    heading_error_rad: f32,
    throttle_norm: f32,
    lateral_offset_norm: f32,
    foveal_deadband_rad: f32,
    combat_target_lock: bool,
    pace_gear: PaceGear,
) -> GazeStrafeSplit {
    let throttle = throttle_norm.clamp(0.0, 1.0);
    let deadband = foveal_deadband_rad.abs().max(0.02);

    match topology {
        ControlTopology::FirstOrThirdPersonGazeLock if !combat_target_lock => {
            // Free-look hallway/open-world locomotion: mouse sweeps headings outside the foveal
            // deadband while W carries forward speed and pulsed A/D handles fine lateral centering!
            let gaze_yaw_delta_rad = if heading_error_rad.abs() > deadband {
                heading_error_rad
            } else {
                0.0
            };
            let residual_angle = if heading_error_rad.abs() <= deadband {
                heading_error_rad
            } else {
                0.0
            };
            let strafe =
                (residual_angle.sin() * throttle + lateral_offset_norm * 0.45).clamp(-1.0, 1.0);
            let forward = (heading_error_rad.cos().max(0.0) * throttle).clamp(0.0, 1.0);
            GazeStrafeSplit {
                gaze_yaw_delta_rad,
                planar_intent: PlanarMoveIntent::from_unit_f32(strafe, forward, pace_gear),
            }
        }
        _ => {
            // Combat target-lock kiting, isometric, fixed-camera 2D, or tank-turn: camera stays
            // fixed on target while 2D WASD Sigma-Delta feathering synthesizes the exact vector!
            GazeStrafeSplit {
                gaze_yaw_delta_rad: 0.0,
                planar_intent: PlanarMoveIntent::from_compass_heading_rad(
                    heading_error_rad,
                    throttle,
                    pace_gear,
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nne_feathering_honors_solid_carrier_secondary_duty_min_dwell_and_socd_hygiene() {
        let mut mod_uncomp = WasdSigmaDeltaModulator::default();
        let cfg = VectorModulatorConfig {
            deadzone_q15: 2_000,
            min_dwell_down_ticks: 4,
            min_dwell_up_ticks: 3,
            diagonal_norm_comp: false,
        };
        // NNE = 22.5 degrees from North (tan(22.5°) = 0.41421356).
        let nne = PlanarMoveIntent::from_compass_heading_rad(
            core::f32::consts::FRAC_PI_8,
            1.0,
            PaceGear::Normal,
        );

        let mut w_ticks = 0u32;
        let mut d_ticks = 0u32;
        let mut current_d_run = 0u8;
        let mut min_observed_d_run = u8::MAX;
        for t in 0..240u32 {
            // Deterministic zero-mean Twin dither pattern.
            let dither = if t % 2 == 0 { 400 } else { -400 };
            let chord = mod_uncomp.step(nne, &cfg, dither);
            assert!(!(chord.w && chord.s), "SOCD violation W+S");
            assert!(!(chord.a && chord.d), "SOCD violation A+D");
            assert!(!chord.a && !chord.s);
            if chord.w {
                w_ticks += 1;
            }
            if chord.d {
                d_ticks += 1;
                current_d_run = current_d_run.saturating_add(1);
            } else if current_d_run > 0 {
                min_observed_d_run = min_observed_d_run.min(current_d_run);
                current_d_run = 0;
            }
        }
        // W is 100% solid carrier across all 240 ticks!
        assert_eq!(w_ticks, 240);
        // Secondary D macroscopic duty over 240 ticks matches tan(22.5°) ≈ 0.414 within ±0.04!
        let d_ratio = d_ticks as f32 / 240.0;
        assert!(
            (d_ratio - 0.414).abs() < 0.045,
            "unexpected uncompensated NNE D ratio: {d_ratio}"
        );
        // Every completed D pulse lasted at least `min_dwell_down_ticks == 4` ticks!
        assert!(
            min_observed_d_run >= 4,
            "pulse shorter than min_dwell_down_ticks: {min_observed_d_run}"
        );

        // Diagonal 1/sqrt(2) compensation increases secondary duty (~0.414 -> ~0.47) to offset
        // engine diagonal speed normalization.
        let cfg_comp = VectorModulatorConfig {
            diagonal_norm_comp: true,
            ..cfg
        };
        let (dx_u, _, _) = WasdSigmaDeltaModulator::compute_octant_duties_q15(nne, &cfg, None);
        let (dx_c, _, _) = WasdSigmaDeltaModulator::compute_octant_duties_q15(nne, &cfg_comp, None);
        assert!(dx_c > dx_u + 1_200);

        // Immediate reversal East -> West clears D before pressing A, and reset() emits KeyUp edges!
        let prev = mod_uncomp.last_chord();
        let wsw = PlanarMoveIntent::from_compass_heading_rad(
            -112.5_f32.to_radians(),
            1.0,
            PaceGear::Sprint,
        );
        let next = mod_uncomp.step(wsw, &cfg, 0);
        assert!(next.a && !next.d && next.sprint_mod);
        let (edges, edge_len) = next.diff_edges_from(prev);
        assert!(edge_len >= 2);
        // Any KeyUp edge strictly precedes all KeyDown edges!
        let first_down = edges[..edge_len]
            .iter()
            .position(|e| e.is_down)
            .unwrap_or(edge_len);
        assert!(edges[..first_down].iter().all(|e| !e.is_down));

        let (release_edges, rel_n) = mod_uncomp.reset();
        assert!(rel_n >= 2);
        assert!(release_edges[..rel_n].iter().all(|e| !e.is_down));
        assert!(mod_uncomp.last_chord().is_neutral());
    }

    #[test]
    fn gaze_strafe_topology_split_and_view_c_directional_bias_adapt_cleanly() {
        // Free-look 3D routes 25° heading error into mouse yaw while keeping strafe near zero.
        let free = split_heading_for_topology(
            ControlTopology::FirstOrThirdPersonGazeLock,
            25.0_f32.to_radians(),
            1.0,
            0.0,
            4.5_f32.to_radians(),
            false,
            PaceGear::Normal,
        );
        assert!(free.gaze_yaw_delta_rad > 0.40);
        assert_eq!(free.planar_intent.strafe_x_q15, 0);
        assert!(free.planar_intent.forward_y_q15 > 28_000);

        // Target-locked combat kiting keeps gaze_yaw_delta_rad == 0 and feathers WASD directly!
        let locked = split_heading_for_topology(
            ControlTopology::FirstOrThirdPersonGazeLock,
            25.0_f32.to_radians(),
            1.0,
            0.0,
            4.5_f32.to_radians(),
            true,
            PaceGear::Normal,
        );
        assert_eq!(locked.gaze_yaw_delta_rad, 0.0);
        assert!(locked.planar_intent.strafe_x_q15 > 12_000);

        // View-C understeer nudge raises secondary duty multiplier for octant 0, band 2.
        let mut bias = DirectionalBiasTable::default();
        bias.nudge_from_understeer(0, 2, 400);
        assert!(bias.multiplier_q14(0, 2) > BIAS_Q14_ONE);
    }
}
