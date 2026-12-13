//! `flow_kinematics`: Pure-Rust 2D visual kinematics graders (`PROP-HOST-CALIBRATION-RUNNER-01`,
//! `PIPELINE.md` `P-48`, `PROP-AUTONOMOUS-COMMISSIONING-01`).
//!
//! Lifts camera translation shift estimation, Focus-of-Expansion (`FoE`) radial looming/contraction,
//! sky-vs-ground vertical depth-parallax shear (`FpsStrafe` vs `TankTurn`), and pitched-down
//! cliff/hazard drop-ahead checks into reusable, zero-`unsafe`, fail-closed engine primitives so
//! `RustJobDeckHost` grades live `Calibrate` and `Play` trials directly without standalone scripts.

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// Module registry entry stacked into `maelstrom_platform::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "reflex.vision.flow-kinematics",
        inputs: &["before-bgra", "after-bgra"],
        outputs: &[
            "shift-estimate",
            "radial-zoom-estimate",
            "parallax-shear-estimate",
            "drop-ahead-report",
        ],
        subscribes: &[DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

/// Minimum spatial mean-absolute gradient required in a scored grey sub-window so uniform/blank
/// frames fail closed instead of matching every shift with zero error.
pub const MIN_SCORED_TEXTURE_GRADIENT: f64 = 1.25;

/// Minimum relative alignment improvement `(unzoomed_mad - best_mad) / unzoomed_mad` required for
/// a radial zoom factor (`!= 1.0`) to beat pure view-bob shift alignment.
pub const MIN_RADIAL_ZOOM_GAIN: f64 = 0.07;

/// Minimum forward expansion factor (`zoom > 1.007`) above `1.0` classifying forward locomotion.
pub const FORWARD_ZOOM_THRESHOLD: f64 = 1.007;

/// Maximum backward contraction factor (`zoom < 0.993`) below `1.0` classifying reverse locomotion.
pub const BACKWARD_ZOOM_THRESHOLD: f64 = 0.993;

/// Candidate radial zoom factors swept across the upper-middle HUD-free world band.
const ZOOM_CANDIDATES: &[f64] = &[
    0.94, 0.96, 0.97, 0.98, 0.99, 0.995, 1.0, 1.005, 1.01, 1.015, 1.02, 1.03, 1.04, 1.06,
];

/// Estimated 2D center-viewport translation between two BGRA frames (in native frame pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShiftEstimate {
    /// Horizontal image displacement (`after` relative to `before`) in native pixels.
    pub dx_px: f64,
    /// Vertical image displacement (`after` relative to `before`) in native pixels.
    pub dy_px: f64,
    /// Best mean-absolute luma difference `[0..255]` at `(dx_px, dy_px)`.
    pub best_mad: f64,
    /// Unshifted (`0, 0`) mean-absolute luma difference `[0..255]`.
    pub zero_shift_mad: f64,
    /// Normalized alignment gain in `[0.0, 1.0]`.
    pub confidence: f64,
}

/// Discrete forward/backward/stationary classification from Focus-of-Expansion radial zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialMotionClass {
    /// Positive optical divergence ($\nabla \cdot \vec{V} > 0$, scene expands outward).
    ForwardExpansion,
    /// Negative optical divergence ($\nabla \cdot \vec{V} < 0$, scene contracts inward).
    BackwardContraction,
    /// Insufficient radial zoom gain over pure unzoomed translation (`impeded` or stationary).
    StationaryOrImpeded,
}

/// Result of Focus-of-Expansion radial zoom grading across the HUD-free upper-middle viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadialZoomEstimate {
    /// Best-fit radial scale factor (`> 1.0` = forward looming, `< 1.0` = backward contraction).
    pub zoom_factor: f64,
    /// Lowest luma MAD achieved across zoom + micro-shift search.
    pub best_mad: f64,
    /// Best luma MAD achieved at `zoom == 1.0` across micro-shifts.
    pub unzoomed_mad: f64,
    /// Relative error reduction `(unzoomed_mad - best_mad) / unzoomed_mad`.
    pub zoom_gain: f64,
    /// Classified physical locomotion outcome.
    pub direction: RadialMotionClass,
}

/// Distinguishes FPS lateral strafing (depth parallax) from pure yaw / tank-turn rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HorizontalMotionMode {
    /// Lower foreground shifts right while distant horizon shifts noticeably less (`A` strafe left).
    FpsStrafeLeft,
    /// Lower foreground shifts left while distant horizon shifts noticeably less (`D` strafe right).
    FpsStrafeRight,
    /// Horizon and foreground shift right uniformly (camera yaw left / tank-turn `A`).
    YawOrTankTurnLeft,
    /// Horizon and foreground shift left uniformly (camera yaw right / tank-turn `D`).
    YawOrTankTurnRight,
    /// Neither band moved above single-pixel noise floor.
    Stationary,
}

/// Two-band horizontal shear estimate separating depth-parallax strafing from rigid yaw rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParallaxShearEstimate {
    /// Horizontal pixel shift measured in the distant sky/horizon band (`10%..36%` Y).
    pub upper_dx_px: f64,
    /// Horizontal pixel shift measured in the near-ground band (`44%..72%` Y).
    pub lower_dx_px: f64,
    /// Depth-parallax shear `lower_dx_px - upper_dx_px`.
    pub vertical_shear_px: f64,
    /// Inferred horizontal control topology mode.
    pub mode: HorizontalMotionMode,
}

/// Safety verdict from inspecting a pitched-down foreground frame prior to a forward step.
#[derive(Debug, Clone, PartialEq)]
pub struct DropAheadSafetyReport {
    /// `true` only when ground texture is continuous and free of void/lava signatures.
    pub safe_to_step: bool,
    /// Mean local luma gradient in the step-ahead trapezoid.
    pub foreground_edge_density: f64,
    /// Fraction `[0.0, 1.0]` of step-ahead pixels matching bright emissive orange/red lava/fire.
    pub lava_or_fire_fraction: f64,
    /// Fraction `[0.0, 1.0]` of step-ahead pixels in near-black abyss/void luma (`< 14`).
    pub void_dark_fraction: f64,
    /// Machine-readable reason (`"ground-continuous"`, `"hazard-lava-or-fire"`, `"hazard-void-drop"`, etc.).
    pub reason: String,
}

fn validate_bgra_pair(
    before: &[u8],
    after: &[u8],
    width: u32,
    height: u32,
) -> Result<usize, &'static str> {
    if width < 32 || height < 32 {
        return Err("frame dimensions must be >= 32x32");
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or("frame byte size overflow")?;
    if before.len() != expected || after.len() != expected {
        return Err("bgra buffer length does not match width * height * 4");
    }
    Ok(expected)
}

/// Box-downscales a BGRA frame to floating-point Rec.601 luma `[0.0, 255.0]`.
fn downscale_gray(bgra: &[u8], width: u32, height: u32, scale: u32) -> (Vec<f32>, u32, u32) {
    let s = scale.max(1);
    let ow = (width / s).max(1);
    let oh = (height / s).max(1);
    let mut out = vec![0.0f32; (ow * oh) as usize];
    let norm = (s * s) as f32;
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = 0u32;
            for dy in 0..s {
                let py = (y * s + dy).min(height - 1);
                for dx in 0..s {
                    let px = (x * s + dx).min(width - 1);
                    let idx = ((py * width + px) * 4) as usize;
                    let b = u32::from(bgra[idx]);
                    let g = u32::from(bgra[idx + 1]);
                    let r = u32::from(bgra[idx + 2]);
                    sum += (29 * b + 150 * g + 77 * r) >> 8;
                }
            }
            out[(y * ow + x) as usize] = sum as f32 / norm;
        }
    }
    (out, ow, oh)
}

fn band_texture_gradient(gray: &[f32], gw: u32, x0: u32, x1: u32, y0: u32, y1: u32) -> f64 {
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut count = 0u64;
    for y in y0..(y1 - 1) {
        for x in x0..(x1 - 1) {
            let c = f64::from(gray[(y * gw + x) as usize]);
            let rx = f64::from(gray[(y * gw + x + 1) as usize]);
            let by = f64::from(gray[((y + 1) * gw + x) as usize]);
            sum += (rx - c).abs() + (by - c).abs();
            count += 2;
        }
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

fn search_band_shift(
    before: &[f32],
    after: &[f32],
    gw: u32,
    gh: u32,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
    max_dx: i32,
    max_dy: i32,
) -> Result<(f64, f64, f64, f64), &'static str> {
    let grad = band_texture_gradient(before, gw, x0, x1, y0, y1);
    if grad < MIN_SCORED_TEXTURE_GRADIENT {
        return Err("insufficient visual texture in scored viewport band");
    }

    let eval_shift = |dx: i32, dy: i32| -> Option<f64> {
        let mut diff_sum = 0.0f64;
        let mut n = 0u64;
        for y in y0..y1 {
            let ay = y as i32 + dy;
            if ay < 0 || ay >= gh as i32 {
                continue;
            }
            for x in x0..x1 {
                let ax = x as i32 + dx;
                if ax < 0 || ax >= gw as i32 {
                    continue;
                }
                let b = f64::from(before[(y * gw + x) as usize]);
                let a = f64::from(after[(ay as u32 * gw + ax as u32) as usize]);
                diff_sum += (a - b).abs();
                n += 1;
            }
        }
        if n < 16 {
            None
        } else {
            Some(diff_sum / n as f64)
        }
    };

    let zero_mad = eval_shift(0, 0).ok_or("scored band too small")?;
    let mut best_dx = 0i32;
    let mut best_dy = 0i32;
    let mut best_mad = zero_mad;

    for dy in -max_dy..=max_dy {
        for dx in -max_dx..=max_dx {
            if let Some(mad) = eval_shift(dx, dy) {
                if mad + 1e-6 < best_mad
                    || ((mad - best_mad).abs() <= 1e-6
                        && (dx * dx + dy * dy) < (best_dx * best_dx + best_dy * best_dy))
                {
                    best_mad = mad;
                    best_dx = dx;
                    best_dy = dy;
                }
            }
        }
    }

    // 1D parabolic sub-pixel refinement around (best_dx, best_dy) when interior to search box.
    let mut sub_dx = f64::from(best_dx);
    if best_dx > -max_dx && best_dx < max_dx {
        if let (Some(m_l), Some(m_r)) = (
            eval_shift(best_dx - 1, best_dy),
            eval_shift(best_dx + 1, best_dy),
        ) {
            let denom = 2.0 * (m_l - 2.0 * best_mad + m_r);
            if denom.abs() > 1e-5 {
                sub_dx += ((m_l - m_r) / denom).clamp(-0.5, 0.5);
            }
        }
    }
    let mut sub_dy = f64::from(best_dy);
    if best_dy > -max_dy && best_dy < max_dy {
        if let (Some(m_u), Some(m_d)) = (
            eval_shift(best_dx, best_dy - 1),
            eval_shift(best_dx, best_dy + 1),
        ) {
            let denom = 2.0 * (m_u - 2.0 * best_mad + m_d);
            if denom.abs() > 1e-5 {
                sub_dy += ((m_u - m_d) / denom).clamp(-0.5, 0.5);
            }
        }
    }

    Ok((sub_dx, sub_dy, best_mad, zero_mad))
}

/// Estimates 2D global camera/viewport translation `(dx_px, dy_px)` across the HUD-free central
/// band (`x: 15%..85%`, `y: 12%..72%`), failing closed on blank/untextured scenes.
pub fn estimate_center_shift_bgra(
    before: &[u8],
    after: &[u8],
    width: u32,
    height: u32,
    max_shift_downscaled: i32,
) -> Result<ShiftEstimate, &'static str> {
    validate_bgra_pair(before, after, width, height)?;
    let scale = (width / 240).clamp(1, 8);
    let (b_gray, gw, gh) = downscale_gray(before, width, height, scale);
    let (a_gray, _, _) = downscale_gray(after, width, height, scale);
    let x0 = (gw * 15 / 100).max(1);
    let x1 = (gw * 85 / 100).min(gw - 1);
    let y0 = (gh * 12 / 100).max(1);
    let y1 = (gh * 72 / 100).min(gh - 1);
    let max_s = max_shift_downscaled.clamp(2, 48);
    let (sdx, sdy, best_mad, zero_shift_mad) =
        search_band_shift(&b_gray, &a_gray, gw, gh, x0, x1, y0, y1, max_s, max_s)?;
    let confidence = if zero_shift_mad <= 0.25 {
        1.0
    } else {
        ((zero_shift_mad - best_mad) / zero_shift_mad).clamp(0.0, 1.0)
    };
    Ok(ShiftEstimate {
        dx_px: sdx * f64::from(scale),
        dy_px: sdy * f64::from(scale),
        best_mad,
        zero_shift_mad,
        confidence,
    })
}

/// Grades Focus-of-Expansion (`FoE`) radial looming/contraction across the upper-middle HUD-free
/// world viewport (`x: 12%..88%`, `y: 10%..72%`) to confirm forward/backward locomotion.
pub fn estimate_radial_zoom_bgra(
    before: &[u8],
    after: &[u8],
    width: u32,
    height: u32,
) -> Result<RadialZoomEstimate, &'static str> {
    validate_bgra_pair(before, after, width, height)?;
    let scale = (width / 240).clamp(1, 8);
    let (b_gray, gw, gh) = downscale_gray(before, width, height, scale);
    let (a_gray, _, _) = downscale_gray(after, width, height, scale);

    let x0 = (gw * 12 / 100).max(1);
    let x1 = (gw * 88 / 100).min(gw - 1);
    let y0 = (gh * 10 / 100).max(1);
    let y1 = (gh * 72 / 100).min(gh - 1);
    if band_texture_gradient(&b_gray, gw, x0, x1, y0, y1) < MIN_SCORED_TEXTURE_GRADIENT {
        return Err("insufficient visual texture for radial zoom grading");
    }

    let cx = f64::from(gw) * 0.5;
    let cy = f64::from(gh) * 0.42;

    let sample_bilinear = |img: &[f32], fx: f64, fy: f64| -> Option<f64> {
        if fx < 0.0 || fy < 0.0 || fx >= f64::from(gw - 1) || fy >= f64::from(gh - 1) {
            return None;
        }
        let ix = fx as u32;
        let iy = fy as u32;
        let tx = fx - f64::from(ix);
        let ty = fy - f64::from(iy);
        let p00 = f64::from(img[(iy * gw + ix) as usize]);
        let p10 = f64::from(img[(iy * gw + ix + 1) as usize]);
        let p01 = f64::from(img[((iy + 1) * gw + ix) as usize]);
        let p11 = f64::from(img[((iy + 1) * gw + ix + 1) as usize]);
        let top = p00 + tx * (p10 - p00);
        let bot = p01 + tx * (p11 - p01);
        Some(top + ty * (bot - top))
    };

    let mut unzoomed_mad = f64::MAX;
    let mut best_mad = f64::MAX;
    let mut best_zoom = 1.0f64;

    for &zoom in ZOOM_CANDIDATES {
        for sdy in -3..=3 {
            for sdx in -3..=3 {
                let mut err = 0.0f64;
                let mut count = 0u64;
                for y in y0..y1 {
                    let fy = cy + (f64::from(y) - cy) * zoom + f64::from(sdy);
                    for x in x0..x1 {
                        let fx = cx + (f64::from(x) - cx) * zoom + f64::from(sdx);
                        if let Some(a_val) = sample_bilinear(&a_gray, fx, fy) {
                            let b_val = f64::from(b_gray[(y * gw + x) as usize]);
                            err += (a_val - b_val).abs();
                            count += 1;
                        }
                    }
                }
                if count >= 32 {
                    let mad = err / count as f64;
                    if (zoom - 1.0).abs() < 1e-6 && mad < unzoomed_mad {
                        unzoomed_mad = mad;
                    }
                    if mad < best_mad {
                        best_mad = mad;
                        best_zoom = zoom;
                    }
                }
            }
        }
    }

    let zoom_gain = if unzoomed_mad <= 1e-5 {
        0.0
    } else {
        ((unzoomed_mad - best_mad) / unzoomed_mad).max(0.0)
    };
    let direction = if zoom_gain >= MIN_RADIAL_ZOOM_GAIN && best_zoom >= FORWARD_ZOOM_THRESHOLD {
        RadialMotionClass::ForwardExpansion
    } else if zoom_gain >= MIN_RADIAL_ZOOM_GAIN && best_zoom <= BACKWARD_ZOOM_THRESHOLD {
        RadialMotionClass::BackwardContraction
    } else {
        RadialMotionClass::StationaryOrImpeded
    };

    Ok(RadialZoomEstimate {
        zoom_factor: best_zoom,
        best_mad,
        unzoomed_mad,
        zoom_gain,
        direction,
    })
}

/// Compares horizontal motion in the upper horizon band (`10%..36%` Y) vs lower near-ground band
/// (`44%..72%` Y) to separate depth-parallax strafing (`FpsStrafe*`) from rigid yaw (`YawOrTankTurn*`).
pub fn classify_horizontal_parallax_bgra(
    before: &[u8],
    after: &[u8],
    width: u32,
    height: u32,
) -> Result<ParallaxShearEstimate, &'static str> {
    validate_bgra_pair(before, after, width, height)?;
    let scale = (width / 240).clamp(1, 8);
    let (b_gray, gw, gh) = downscale_gray(before, width, height, scale);
    let (a_gray, _, _) = downscale_gray(after, width, height, scale);

    let x0 = (gw * 15 / 100).max(1);
    let x1 = (gw * 85 / 100).min(gw - 1);
    let uy0 = (gh * 10 / 100).max(1);
    let uy1 = (gh * 36 / 100).min(gh - 1);
    let ly0 = (gh * 44 / 100).max(1);
    let ly1 = (gh * 72 / 100).min(gh - 1);

    let (u_dx, _, _, _) = search_band_shift(&b_gray, &a_gray, gw, gh, x0, x1, uy0, uy1, 24, 4)?;
    let (l_dx, _, _, _) = search_band_shift(&b_gray, &a_gray, gw, gh, x0, x1, ly0, ly1, 24, 4)?;

    let upper_dx_px = u_dx * f64::from(scale);
    let lower_dx_px = l_dx * f64::from(scale);
    let vertical_shear_px = lower_dx_px - upper_dx_px;
    let noise_floor = f64::from(scale) * 0.75;

    let mode = if lower_dx_px.abs() <= noise_floor && upper_dx_px.abs() <= noise_floor {
        HorizontalMotionMode::Stationary
    } else if lower_dx_px.abs() >= upper_dx_px.abs() * 1.55 + noise_floor {
        if lower_dx_px > 0.0 {
            HorizontalMotionMode::FpsStrafeLeft
        } else {
            HorizontalMotionMode::FpsStrafeRight
        }
    } else if upper_dx_px > noise_floor && lower_dx_px > 0.0 {
        HorizontalMotionMode::YawOrTankTurnLeft
    } else if upper_dx_px < -noise_floor && lower_dx_px < 0.0 {
        HorizontalMotionMode::YawOrTankTurnRight
    } else if lower_dx_px > noise_floor {
        HorizontalMotionMode::FpsStrafeLeft
    } else if lower_dx_px < -noise_floor {
        HorizontalMotionMode::FpsStrafeRight
    } else {
        HorizontalMotionMode::Stationary
    };

    Ok(ParallaxShearEstimate {
        upper_dx_px,
        lower_dx_px,
        vertical_shear_px,
        mode,
    })
}

/// Evaluates a pitched-down foreground frame (`x: 30%..70%`, `y: 45%..78%`) for lava/fire chroma
/// or untextured abyss/void drop-offs before dispatching a translation step.
pub fn evaluate_drop_ahead_cliff_bgra(
    pitched_down_bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<DropAheadSafetyReport, &'static str> {
    validate_bgra_pair(pitched_down_bgra, pitched_down_bgra, width, height)?;
    let x0 = (width * 30 / 100).max(1);
    let x1 = (width * 70 / 100).min(width - 1);
    let y0 = (height * 45 / 100).max(1);
    let y1 = (height * 78 / 100).min(height - 1);
    if x1 <= x0 + 2 || y1 <= y0 + 2 {
        return Err("drop-ahead band too small");
    }

    let mut lava_px = 0u64;
    let mut void_px = 0u64;
    let mut total_px = 0u64;
    let mut grad_sum = 0.0f64;
    let mut grad_n = 0u64;

    for y in y0..y1 {
        for x in x0..x1 {
            let idx = ((y * width + x) * 4) as usize;
            let b = u32::from(pitched_down_bgra[idx]);
            let g = u32::from(pitched_down_bgra[idx + 1]);
            let r = u32::from(pitched_down_bgra[idx + 2]);
            let luma = (29 * b + 150 * g + 77 * r) >> 8;
            total_px += 1;

            if r >= 200 && g <= 145 && b <= 45 && r > g + 55 {
                lava_px += 1;
            }
            if luma < 14 {
                void_px += 1;
            }
            if x + 1 < x1 && y + 1 < y1 {
                let idx_r = ((y * width + x + 1) * 4) as usize;
                let idx_d = (((y + 1) * width + x) * 4) as usize;
                let luma_r = (29 * u32::from(pitched_down_bgra[idx_r])
                    + 150 * u32::from(pitched_down_bgra[idx_r + 1])
                    + 77 * u32::from(pitched_down_bgra[idx_r + 2]))
                    >> 8;
                let luma_d = (29 * u32::from(pitched_down_bgra[idx_d])
                    + 150 * u32::from(pitched_down_bgra[idx_d + 1])
                    + 77 * u32::from(pitched_down_bgra[idx_d + 2]))
                    >> 8;
                grad_sum += f64::from(luma.abs_diff(luma_r) + luma.abs_diff(luma_d));
                grad_n += 2;
            }
        }
    }

    let total_f = (total_px.max(1)) as f64;
    let lava_or_fire_fraction = lava_px as f64 / total_f;
    let void_dark_fraction = void_px as f64 / total_f;
    let foreground_edge_density = if grad_n == 0 {
        0.0
    } else {
        grad_sum / grad_n as f64
    };

    let (safe_to_step, reason) = if lava_or_fire_fraction > 0.06 {
        (false, "hazard-lava-or-fire")
    } else if void_dark_fraction > 0.65 && foreground_edge_density < 1.5 {
        (false, "hazard-void-drop")
    } else if foreground_edge_density < 0.75 {
        (false, "insufficient-ground-texture")
    } else {
        (true, "ground-continuous")
    };

    Ok(DropAheadSafetyReport {
        safe_to_step,
        foreground_edge_density,
        lava_or_fire_fraction,
        void_dark_fraction,
        reason: reason.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn textured_bgra(w: u32, h: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                // Multi-frequency non-periodic spatial field so unique global alignment exists.
                let fx = x as f64 * 0.11;
                let fy = y as f64 * 0.09;
                let v = (128.0
                    + 55.0 * (fx.sin() * fy.cos())
                    + 35.0 * ((fx * 0.37 + 1.1).cos())
                    + 25.0 * ((fy * 0.43 - 0.7).sin()))
                .clamp(18.0, 240.0) as u8;
                let i = ((y * w + x) * 4) as usize;
                buf[i] = v;
                buf[i + 1] = v;
                buf[i + 2] = v;
                buf[i + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn center_shift_recovers_translation_and_rejects_blank_frames() {
        let (w, h) = (240, 160);
        let blank = vec![80u8; (w * h * 4) as usize];
        assert!(estimate_center_shift_bgra(&blank, &blank, w, h, 12).is_err());

        let before = textured_bgra(w, h);
        let mut after = vec![0u8; before.len()];
        let (shift_x, shift_y) = (6i32, -4i32);
        for y in 0..h {
            for x in 0..w {
                let sx = (x as i32 - shift_x).clamp(0, w as i32 - 1) as u32;
                let sy = (y as i32 - shift_y).clamp(0, h as i32 - 1) as u32;
                let dst = ((y * w + x) * 4) as usize;
                let src = ((sy * w + sx) * 4) as usize;
                after[dst..dst + 4].copy_from_slice(&before[src..src + 4]);
            }
        }

        let est = estimate_center_shift_bgra(&before, &after, w, h, 16).expect("shift");
        assert!((est.dx_px - 6.0).abs() <= 1.2, "got {:?}", est);
        assert!((est.dy_px - (-4.0)).abs() <= 1.2, "got {:?}", est);
        assert!(est.confidence > 0.75);
    }

    #[test]
    fn radial_zoom_distinguishes_forward_expansion_from_backward_contraction() {
        let (w, h) = (240, 160);
        let before = textured_bgra(w, h);
        let cx = w as f64 * 0.5;
        let cy = h as f64 * 0.42;

        let warp = |zoom: f64| -> Vec<u8> {
            let mut out = vec![0u8; before.len()];
            for y in 0..h {
                for x in 0..w {
                    // Forward looming expands scene by `zoom`, so `after(x, y) = before(cx + (x-cx)/zoom, ...)`.
                    let sx = (cx + (x as f64 - cx) / zoom)
                        .round()
                        .clamp(0.0, (w - 1) as f64) as u32;
                    let sy = (cy + (y as f64 - cy) / zoom)
                        .round()
                        .clamp(0.0, (h - 1) as f64) as u32;
                    let dst = ((y * w + x) * 4) as usize;
                    let src = ((sy * w + sx) * 4) as usize;
                    out[dst..dst + 4].copy_from_slice(&before[src..src + 4]);
                }
            }
            out
        };

        let fwd_after = warp(1.03);
        let fwd = estimate_radial_zoom_bgra(&before, &fwd_after, w, h).expect("fwd zoom");
        assert_eq!(
            fwd.direction,
            RadialMotionClass::ForwardExpansion,
            "{fwd:?}"
        );
        assert!(fwd.zoom_factor > 1.01);

        let back_after = warp(0.97);
        let back = estimate_radial_zoom_bgra(&before, &back_after, w, h).expect("back zoom");
        assert_eq!(
            back.direction,
            RadialMotionClass::BackwardContraction,
            "{back:?}"
        );
        assert!(back.zoom_factor < 0.99);
    }

    #[test]
    fn parallax_separates_fps_strafe_from_tank_turn_and_drop_ahead_flags_lava_or_void() {
        let (w, h) = (240, 160);
        let before = textured_bgra(w, h);

        // 1. FPS strafe left: distant upper sky barely moves (+1 px), near foreground shifts +8 px.
        let mut strafe = vec![0u8; before.len()];
        for y in 0..h {
            let dx = if y < h * 38 / 100 { 1i32 } else { 8i32 };
            for x in 0..w {
                let sx = (x as i32 - dx).clamp(0, w as i32 - 1) as u32;
                let dst = ((y * w + x) * 4) as usize;
                let src = ((y * w + sx) * 4) as usize;
                strafe[dst..dst + 4].copy_from_slice(&before[src..src + 4]);
            }
        }
        let p_strafe = classify_horizontal_parallax_bgra(&before, &strafe, w, h).expect("strafe");
        assert_eq!(
            p_strafe.mode,
            HorizontalMotionMode::FpsStrafeLeft,
            "{p_strafe:?}"
        );

        // 2. Tank-turn / yaw left: both sky and ground shift uniformly by +7 px.
        let mut yaw = vec![0u8; before.len()];
        for y in 0..h {
            for x in 0..w {
                let sx = (x as i32 - 7).clamp(0, w as i32 - 1) as u32;
                let dst = ((y * w + x) * 4) as usize;
                let src = ((y * w + sx) * 4) as usize;
                yaw[dst..dst + 4].copy_from_slice(&before[src..src + 4]);
            }
        }
        let p_yaw = classify_horizontal_parallax_bgra(&before, &yaw, w, h).expect("yaw");
        assert_eq!(
            p_yaw.mode,
            HorizontalMotionMode::YawOrTankTurnLeft,
            "{p_yaw:?}"
        );

        // 3. Safe ground vs lava hazard vs void drop.
        let safe_rep = evaluate_drop_ahead_cliff_bgra(&before, w, h).expect("safe ground");
        assert!(safe_rep.safe_to_step, "{safe_rep:?}");

        let mut lava = before.clone();
        for y in (h * 50 / 100)..(h * 70 / 100) {
            for x in (w * 35 / 100)..(w * 65 / 100) {
                let i = ((y * w + x) * 4) as usize;
                lava[i] = 10; // B
                lava[i + 1] = 85; // G
                lava[i + 2] = 240; // R
            }
        }
        let lava_rep = evaluate_drop_ahead_cliff_bgra(&lava, w, h).expect("lava");
        assert!(!lava_rep.safe_to_step);
        assert_eq!(lava_rep.reason, "hazard-lava-or-fire");

        let void_frame = vec![4u8; before.len()];
        let void_rep = evaluate_drop_ahead_cliff_bgra(&void_frame, w, h).expect("void");
        assert!(!void_rep.safe_to_step);
        assert_eq!(void_rep.reason, "hazard-void-drop");
    }
}
